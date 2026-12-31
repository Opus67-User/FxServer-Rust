use std::{
    fmt,
    fs::File,
    io::{BufWriter, Write},
    path::{Component, Path},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, ensure};

use crate::config::StartupState;

struct Log {
    name: Vec<u8>,
    file: Option<BufWriter<File>>,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static LOG: Mutex<Log> = Mutex::new(Log {
    name: Vec::new(),
    file: None,
});

fn log() -> MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

fn create(root: &Path, name: &[u8]) -> Result<File> {
    let name = Path::new(std::str::from_utf8(name)?);
    ensure!(
        name.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "use a file name inside the server data folder"
    );
    let path = root.join(name);
    File::create(&path).with_context(|| format!("cannot write {}", path.display()))
}

impl Log {
    fn configure(&mut self, state: &StartupState) {
        let name = state.convar(b"onesync_logfile").unwrap_or_default();
        if self.name == name {
            return;
        }
        self.name = name.to_vec();
        self.file = None;
        if !name.is_empty() {
            match create(&state.server_root, name) {
                Ok(file) => self.file = Some(BufWriter::new(file)),
                Err(error) => crate::console::error!("Could not open onesync_logFile: {error:#}"),
            }
        }
    }

    fn write(&mut self, line: fmt::Arguments<'_>) {
        let failed = self
            .file
            .as_mut()
            .is_some_and(|file| writeln!(file, "{line}").is_err());
        if failed {
            self.file = None;
            crate::console::error!("Could not write onesync_logFile. The log is closed.");
        }
    }
}

pub(super) fn configure(state: &StartupState) {
    let mut log = log();
    log.configure(state);
    ENABLED.store(log.file.is_some(), Ordering::Relaxed);
}

pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(super) fn write(line: fmt::Arguments<'_>) {
    let mut log = log();
    log.write(line);
    ENABLED.store(log.file.is_some(), Ordering::Relaxed);
}

pub(super) fn flush() {
    if enabled()
        && let Some(file) = &mut log().file
    {
        let _ = file.flush();
    }
}

macro_rules! event_log {
    ($($line:tt)*) => {
        if $crate::server::onesync::event_log::enabled() {
            $crate::server::onesync::event_log::write(format_args!($($line)*));
        }
    };
}
pub(super) use event_log;

#[test]
fn the_log_stays_in_the_server_folder_and_closes_when_it_is_turned_off() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let mut config = crate::config::ServerConfig::default();
    config.server_root = directory.path().to_owned();
    let state = StartupState::new(&config);
    let mut log = Log {
        name: Vec::new(),
        file: None,
    };
    let configure = |log: &mut Log, name: &str| {
        StartupState::write(&state).set_convar(b"onesync_logFile", name.as_bytes());
        log.configure(&StartupState::read(&state));
        log.file.is_some()
    };
    for outside in [
        "../outside.log",
        "C:/outside.log",
        "/outside.log",
        "a/../../b",
    ] {
        assert!(!configure(&mut log, outside), "{outside}");
    }
    assert!(configure(&mut log, "onesync.log"));
    log.write(format_args!("creating entity 5 for client 1"));
    assert!(!configure(&mut log, ""));
    let text = std::fs::read_to_string(directory.path().join("onesync.log"))?;
    assert_eq!(text, "creating entity 5 for client 1\n");
    Ok(())
}
