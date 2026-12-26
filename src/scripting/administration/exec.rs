use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

use super::{Administration, ConsoleInput, StartupState, private_convar};

const FILE_BYTES: u64 = 1024 * 1024;
const TOTAL_BYTES: u64 = 8 * FILE_BYTES;
const FILES: usize = 128;
const COMMANDS: usize = 16_384;
const DEPTH: usize = 32;

pub(super) struct PausedConfig {
    pub(super) until: Instant,
    commands: VecDeque<ConsoleInput>,
    principals: Vec<String>,
    source: u16,
    caller: Option<String>,
}

#[derive(Default)]
pub(super) struct Execution {
    stack: Vec<PathBuf>,
    files: usize,
    bytes: u64,
    commands: usize,
}

fn resolve(root: &Path, name: &str) -> Option<PathBuf> {
    if name.starts_with('@') {
        return None;
    }
    let relative = crate::scripting::manifest::relative_path(name).ok()?;
    let root = root.canonicalize().ok()?;
    let path = root.join(relative).canonicalize().ok()?;
    (path.starts_with(root) && path.extension()?.eq_ignore_ascii_case("cfg") && path.is_file())
        .then_some(path)
}

impl Execution {
    fn enter(&mut self, root: &Path, name: &str) -> Result<String, String> {
        if self.stack.is_empty() {
            *self = Self::default();
        }
        if self.stack.len() >= DEPTH {
            return Err(format!("nested exec depth limit exceeded: {name}\n"));
        }
        if self.files >= FILES {
            return Err("too many runtime configuration files\n".into());
        }
        self.files += 1;
        let missing = || format!("No such config file: {name}\n");
        let path = resolve(root, name).ok_or_else(missing)?;
        if self.stack.contains(&path) {
            return Err(format!("cyclic exec: {name}\n"));
        }
        let limit = FILE_BYTES.min(TOTAL_BYTES - self.bytes);
        let mut bytes = Vec::new();
        File::open(&path)
            .map_err(|_| missing())?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| format!("cannot read config {name}\n"))?;
        if bytes.len() as u64 > limit {
            return Err(format!("runtime config byte limit exceeded: {name}\n"));
        }
        self.bytes += bytes.len() as u64;
        let text =
            String::from_utf8(bytes).map_err(|_| format!("invalid UTF-8 in config {name}\n"))?;
        self.stack.push(path);
        Ok(text)
    }
}

impl Administration {
    pub(super) fn execute_config(
        &self,
        name: &str,
        principals: &[String],
        source: u16,
        caller: Option<&str>,
    ) {
        let root = StartupState::read(&self.state).server_root.clone();
        let result = self.exec.borrow_mut().enter(&root, name);
        match result {
            Err(message) => self.diagnostic(&message),
            Ok(text) => {
                let commands = ConsoleInput::line(text.trim_start_matches('\u{feff}')).collect();
                self.run_config(commands, principals, source, caller);
                self.exec.borrow_mut().stack.pop();
            }
        }
    }

    /// A `wait` in a file holds back the rest of that file only.
    fn run_config(
        &self,
        mut commands: VecDeque<ConsoleInput>,
        principals: &[String],
        source: u16,
        caller: Option<&str>,
    ) {
        while let Some(input) = commands.pop_front() {
            if self.exec.borrow().commands >= COMMANDS {
                self.diagnostic("runtime command limit exceeded\n");
                break;
            }
            self.exec.borrow_mut().commands += 1;
            if matches!(input.name.as_str(), "set" | "seta" | "sets" | "setr")
                && input.args.first().is_some_and(|key| private_convar(key))
            {
                continue;
            }
            if input.name != "wait" {
                self.dispatch(input, principals.to_vec(), source, caller);
                continue;
            }
            let wait = || self.dispatch(input, principals.to_vec(), source, caller);
            if let Some(until) = self.own_wait(wait) {
                let mut paused = self.paused.borrow_mut();
                if paused.len() >= FILES {
                    self.diagnostic("too many waiting configuration files\n");
                } else {
                    paused.push(PausedConfig {
                        until,
                        commands,
                        principals: principals.to_vec(),
                        source,
                        caller: caller.map(str::to_owned),
                    });
                }
                return;
            }
        }
    }

    pub(in crate::scripting) fn resume_config(&self, now: Instant) -> bool {
        let mut paused = self.paused.borrow_mut();
        let Some(index) = paused.iter().position(|config| config.until <= now) else {
            return false;
        };
        let config = paused.remove(index);
        drop(paused);
        self.exec.replace(Execution::default());
        self.run_config(
            config.commands,
            &config.principals,
            config.source,
            config.caller.as_deref(),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use std::fs;

    #[test]
    fn runtime_exec_checks_acl_order_reload_and_boundaries() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("server");
        fs::create_dir(&root)?;
        fs::write(temp.path().join("outside.cfg"), "set phase escaped")?;
        fs::write(
            root.join("outer.cfg"),
            "set phase first\nexec child.cfg; set phase last",
        )?;
        fs::write(root.join("child.cfg"), "set phase middle\nset nested yes")?;
        fs::write(root.join("cycle.cfg"), "exec ./cycle.cfg")?;
        let state = StartupState::new(&ServerConfig::default());
        StartupState::write(&state).server_root = root.clone();
        let admin = Administration::new(state, None, None, Default::default(), Default::default());
        let run =
            |line| admin.capture_console(|| admin.terminal(ConsoleInput::single(line).unwrap()));
        let script = || admin.capture_console(|| admin.execute("probe", "exec child.cfg"));
        assert_eq!(script(), "Access denied for command exec.\n");
        run("add_ace resource.probe command.exec allow");
        assert_eq!(script(), "Access denied for command set.\n".repeat(2));
        assert!(StartupState::read(&admin.state).convar(b"phase").is_none());
        assert_eq!(run("exec outer.cfg"), "");
        let value = |key: &[u8]| {
            StartupState::read(&admin.state)
                .convar(key)
                .unwrap()
                .to_vec()
        };
        assert_eq!(value(b"phase"), b"last");
        assert_eq!(value(b"nested"), b"yes");
        fs::write(root.join("child.cfg"), "set phase reloaded")?;
        assert_eq!(run("exec child.cfg"), "");
        fs::write(
            root.join("pause.cfg"),
            "set phase before\nwait 60000\nset phase after",
        )?;
        run("exec pause.cfg");
        assert_eq!(value(b"phase"), b"before");
        assert!(!admin.holding() && !admin.run_waiting(Instant::now()));
        assert!(admin.run_waiting(Instant::now() + std::time::Duration::from_secs(61)));
        assert_eq!(value(b"phase"), b"after");
        assert_eq!(run("exec child.cfg"), "");
        assert_eq!(run("exec absent.cfg"), "No such config file: absent.cfg\n");
        assert_eq!(
            run("exec ../outside.cfg"),
            "No such config file: ../outside.cfg\n"
        );
        assert_eq!(run("exec cycle.cfg"), "cyclic exec: ./cycle.cfg\n");
        for i in 0..=DEPTH {
            fs::write(root.join(format!("{i}.cfg")), format!("exec {}.cfg", i + 1))?;
        }
        assert_eq!(
            run("exec 0.cfg"),
            "nested exec depth limit exceeded: 32.cfg\n"
        );
        assert_eq!(value(b"phase"), b"reloaded");
        Ok(())
    }
}
