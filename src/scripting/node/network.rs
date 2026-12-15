use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};
use ring::digest::{self, SHA256};

use super::{node_command, script_digest};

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

pub(super) fn allow(command: &mut Command, server_root: &Path) -> Result<()> {
    thread_local! {
        static FLAGS: RefCell<HashMap<PathBuf, (Stamp, bool)>> = RefCell::default();
    }
    let executable = Path::new(command.get_program());
    let supported = FLAGS.with_borrow_mut(|flags| -> Result<bool> {
        let Some(current) = stamp(executable) else {
            return probe(executable);
        };
        if let Some(&(saved, value)) = flags.get(executable)
            && saved == current
        {
            return Ok(value);
        }
        let value = if cfg!(windows)
            && server_root.is_absolute()
            && executable
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            let key = script_digest(executable.as_os_str().as_encoded_bytes());
            let path = server_root.join(format!(".fxserver-node-flag-v1-{key}"));
            cached_flag(executable, &path, current, || probe(executable))?
        } else {
            probe(executable)?
        };
        flags.insert(executable.to_owned(), (current, value));
        Ok(value)
    })?;
    if supported {
        command.arg("--allow-net");
    }
    Ok(())
}

fn probe(executable: &Path) -> Result<bool> {
    let output = node_command(executable)?
        .args([
            "-p",
            "process.allowedNodeEnvironmentFlags.has('--allow-net')",
        ])
        .output()
        .context("checking Node network permission support")?;
    let flag = String::from_utf8(output.stdout)?;
    ensure!(
        output.status.success() && matches!(flag.trim(), "true" | "false"),
        "cannot determine network flags for {}",
        executable.display()
    );
    Ok(flag.trim() == "true")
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

fn record(mut hash: digest::Context, supported: bool) -> digest::Digest {
    hash.update(&[u8::from(supported)]);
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
    probe: impl FnOnce() -> Result<bool>,
) -> Result<bool> {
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
        let hit = [false, true]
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
fn network_flag_cache_tracks_content_and_does_not_save_failures() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let executable = directory.path().join("node.exe");
    let cache = directory.path().join("flag");
    fs::write(&executable, b"v022")?;
    let first = stamp(&executable).unwrap();
    assert!(!cached_flag(&executable, &cache, first, || Ok(false))?);
    assert!(!cached_flag(&executable, &cache, first, || panic!(
        "unexpected probe"
    ))?);
    fs::write(&executable, b"v026")?;
    fs::File::options()
        .write(true)
        .open(&executable)?
        .set_modified(first.modified)?;
    let current = stamp(&executable).unwrap();
    assert!(first == current);
    assert!(cached_flag(&executable, &cache, current, || Ok(true))?);
    assert!(cached_flag(&executable, &cache, current, || panic!(
        "unexpected probe"
    ))?);
    fs::write(&cache, [0; 32])?;
    assert!(
        cached_flag(&executable, &cache, current, || anyhow::bail!(
            "probe failed"
        ))
        .is_err()
    );
    assert_eq!(fs::read(&cache)?, [0; 32]);
    assert!(cached_flag(&executable, &cache, current, || Ok(true))?);
    fs::write(&cache, b"short")?;
    assert!(
        cached_flag(&executable, &cache, current, || {
            fs::write(&executable, b"replacement")?;
            Ok(true)
        })
        .is_err()
    );
    assert_eq!(fs::read(&cache)?, b"short");
    let current = stamp(&executable).unwrap();
    assert!(cached_flag(&executable, directory.path(), current, || Ok(
        true
    ))?);
    assert!(cached_flag(
        &executable,
        &directory.path().join("absent/flag"),
        current,
        || Ok(true)
    )?);
    Ok(())
}
