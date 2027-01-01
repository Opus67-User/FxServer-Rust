use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    thread,
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};
use ring::digest::{self, SHA256};

use super::{node_command, script_digest};
use crate::config::ServerConfig;

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    size: u64,
    modified: SystemTime,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = path.metadata().ok()?;
    Some(Stamp {
        size: metadata.len(),
        modified: metadata.modified().ok()?,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Support {
    pub(super) network: bool,
    pub(super) drops_permissions: bool,
}

impl Support {
    const ALL: [Self; 4] = [
        Self::new(false, false),
        Self::new(false, true),
        Self::new(true, false),
        Self::new(true, true),
    ];

    const fn new(network: bool, drops_permissions: bool) -> Self {
        Self {
            network,
            drops_permissions,
        }
    }
}

fn record_path(executable: &Path, server_root: &Path) -> Option<PathBuf> {
    let recorded = cfg!(windows)
        && server_root.is_absolute()
        && executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    recorded.then(|| {
        let key = script_digest(executable.as_os_str().as_encoded_bytes());
        server_root.join(format!(".fxserver-node-flag-v1-{key}"))
    })
}

pub(crate) fn check_ahead(config: &ServerConfig) {
    let Some(executable) = config.node_executable.clone() else {
        return;
    };
    let server_root = config.server_root.clone();
    if record_path(&executable, &server_root).is_some_and(|path| path.is_file()) {
        let _ = thread::Builder::new().spawn(move || support(&executable, &server_root));
    }
}

static KNOWN: Mutex<BTreeMap<PathBuf, (Stamp, Support)>> = Mutex::new(BTreeMap::new());

#[cfg(any(fxserver_bundle, test))]
const BUNDLED: Support = Support::new(true, true);

#[cfg(any(fxserver_bundle, test))]
pub(crate) fn trust_bundled(executable: PathBuf) {
    if let Some(current) = stamp(&executable) {
        KNOWN
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(executable, (current, BUNDLED));
    }
}

fn support(executable: &Path, server_root: &Path) -> Result<Support> {
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    let Some(current) = stamp(executable) else {
        return probe(executable);
    };
    if let Some(&(saved, value)) = known.get(executable)
        && saved == current
    {
        return Ok(value);
    }
    let value = match record_path(executable, server_root) {
        Some(path) => cached_flag(executable, &path, current, || probe(executable))?,
        None => probe(executable)?,
    };
    known.insert(executable.to_owned(), (current, value));
    Ok(value)
}

pub(super) fn allow(command: &mut Command, server_root: &Path) -> Result<Support> {
    let supported = support(Path::new(command.get_program()), server_root)?;
    if supported.network {
        command.arg("--allow-net");
    }
    Ok(supported)
}

fn probe(executable: &Path) -> Result<Support> {
    let output = node_command(executable)?
        .args([
            "-p",
            "`${process.allowedNodeEnvironmentFlags.has('--allow-net')} ${typeof process.permission?.drop}`",
        ])
        .output()
        .context("checking Node network permission support")?;
    let answer = String::from_utf8(output.stdout)?;
    let (network, drop) = answer.trim().split_once(' ').unwrap_or_default();
    ensure!(
        output.status.success() && matches!(network, "true" | "false"),
        "cannot determine network flags for {}",
        executable.display()
    );
    Ok(Support::new(network == "true", drop == "function"))
}

fn fingerprint(executable: &Path) -> std::io::Result<digest::Context> {
    let mut file = fs::File::open(executable)?;
    let mut hash = digest::Context::new(&SHA256);
    let mut bytes = [0; 65536];
    loop {
        let n = file.read(&mut bytes)?;
        if n == 0 {
            return Ok(hash);
        }
        hash.update(&bytes[..n]);
    }
}

fn record(mut hash: digest::Context, supported: Support) -> digest::Digest {
    hash.update(&[
        u8::from(supported.network),
        u8::from(supported.drops_permissions),
    ]);
    hash.finish()
}

fn save_record(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("missing server root")?)?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

fn cached_flag(
    executable: &Path,
    path: &Path,
    current: Stamp,
    probe: impl FnOnce() -> Result<Support>,
) -> Result<Support> {
    let saved = match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return probe(),
        Ok(meta) if meta.len() == 32 => {
            let mut bytes = [0; 32];
            fs::File::open(path)
                .and_then(|mut file| file.read_exact(&mut bytes))
                .ok()
                .map(|()| bytes)
        }
        _ => None,
    };
    let (value, update) = if let Some(saved) = saved {
        let Ok(hash) = fingerprint(executable) else {
            return probe();
        };
        let hit = Support::ALL
            .into_iter()
            .find(|&value| record(hash.clone(), value).as_ref() == saved);
        match hit {
            Some(value) => (value, None),
            None => (probe()?, Some(hash)),
        }
    } else {
        thread::scope(|scope| {
            let task = thread::Builder::new()
                .spawn_scoped(scope, || fingerprint(executable))
                .ok();
            let value = probe()?;
            let hash = task.and_then(|task| task.join().ok()?.ok());
            Ok::<_, anyhow::Error>((value, hash))
        })?
    };
    ensure!(
        stamp(executable) == Some(current),
        "Node executable changed while checking network support"
    );
    if let Some(hash) = update {
        let _ = save_record(path, record(hash, value).as_ref());
    }
    Ok(value)
}

#[test]
fn the_verified_bundled_node_is_not_started_to_ask_for_its_flags() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let executable = directory.path().join("node.exe");
    fs::write(&executable, b"not a program")?;
    trust_bundled(executable.clone());
    assert_eq!(support(&executable, directory.path())?, BUNDLED);
    fs::write(&executable, b"another file")?;
    assert!(support(&executable, directory.path()).is_err());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE with the bundled Node.js version"]
fn node_bundled_flags_match_the_program() -> Result<()> {
    let executable = PathBuf::from(std::env::var("NODE_EXECUTABLE")?);
    assert_eq!(probe(&executable)?, BUNDLED);
    Ok(())
}

#[test]
fn network_flag_cache_tracks_content_and_does_not_save_failures() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let executable = directory.path().join("node.exe");
    let cache = directory.path().join("flag");
    fs::write(&executable, b"v022")?;
    let first = stamp(&executable).unwrap();
    let old = Support::new(false, true);
    let new = Support::new(true, false);
    assert_eq!(cached_flag(&executable, &cache, first, || Ok(old))?, old);
    let saved = cached_flag(&executable, &cache, first, || panic!("unexpected probe"))?;
    assert_eq!(saved, old);
    fs::write(&executable, b"v026")?;
    fs::File::options()
        .write(true)
        .open(&executable)?
        .set_modified(first.modified)?;
    let current = stamp(&executable).unwrap();
    assert!(first == current);
    assert_eq!(cached_flag(&executable, &cache, current, || Ok(new))?, new);
    let saved = cached_flag(&executable, &cache, current, || panic!("unexpected probe"))?;
    assert_eq!(saved, new);
    fs::write(&cache, [0; 32])?;
    assert!(
        cached_flag(&executable, &cache, current, || anyhow::bail!(
            "probe failed"
        ))
        .is_err()
    );
    assert_eq!(fs::read(&cache)?, [0; 32]);
    assert_eq!(cached_flag(&executable, &cache, current, || Ok(new))?, new);
    fs::write(&cache, b"short")?;
    assert!(
        cached_flag(&executable, &cache, current, || {
            fs::write(&executable, b"replacement")?;
            Ok(new)
        })
        .is_err()
    );
    assert_eq!(fs::read(&cache)?, b"short");
    let current = stamp(&executable).unwrap();
    for path in [
        directory.path().to_owned(),
        directory.path().join("absent/flag"),
    ] {
        assert_eq!(cached_flag(&executable, &path, current, || Ok(new))?, new);
    }
    Ok(())
}
