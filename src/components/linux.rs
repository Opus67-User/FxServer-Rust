use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    os::fd::AsFd,
    path::Path,
    process::{Child, Stdio},
    thread::JoinHandle,
    time::Instant,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::{
    escrow::{Bridge, Runtime},
    fingerprint,
};
use crate::escrow::{
    LICENSE_HOST, MAX_FILE, original_host, read_packet,
    requests::{Listener, inherited},
    write_packet,
};

const BUILD: &str = "38790";
const FINGERPRINT: &str = "7d003cec04b9a29e8a954efc6aa93f6b62657389a0025eb521718de0e33941ee";
const EDITABLE: &str = "citizen/system_resources";
const MAX_REASON: usize = 8192;
const ESCAPE: u8 = 0x1b;
const MAX_REPLY: usize = 16 * 1024 * 1024;

type Entry = (String, File, [u8; 32]);

fn runtime_files(root: &Path, directory: &Path, files: &mut Vec<Entry>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path
            .strip_prefix(root)?
            .to_str()
            .context("non-Unicode runtime path")?
            .to_owned();
        if name == EDITABLE {
            continue;
        }
        if path.symlink_metadata()?.is_dir() {
            runtime_files(root, &path, files)?;
            continue;
        }
        let Ok(target) = path.canonicalize() else {
            continue;
        };
        if !target.starts_with(root) || !target.is_file() {
            continue;
        }
        let file = File::open(target).with_context(|| format!("cannot open {name}"))?;
        files.push((name, file, [0; 32]));
    }
    Ok(())
}

fn verify(runtime: &Path) -> Result<()> {
    let root = runtime
        .canonicalize()
        .context("cannot open the Cfx runtime")?;
    let mut files = Vec::new();
    runtime_files(&root, &root, &mut files)?;
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let found = fingerprint(&mut files)?;
    ensure!(
        found == FINGERPRINT,
        "the cfx folder differs from the original Linux build {BUILD} (found {found}). Delete it and run ./start.sh --cfx"
    );
    Ok(())
}

struct Host {
    socket: File,
}

impl Bridge for Host {
    fn invoke(&mut self, request: &Value, bytes: &mut Vec<u8>) -> Result<Value> {
        write_packet(&mut self.socket, &serde_json::to_vec(request)?)?;
        write_packet(&mut self.socket, bytes)?;
        let reply = read_packet(&mut self.socket, MAX_REPLY)?;
        *bytes = read_packet(&mut self.socket, MAX_FILE)?;
        ensure!(!reply.is_empty(), "Cfx resource request failed");
        Ok(serde_json::from_slice(&reply)?)
    }
}

fn last_message(output: impl Read) -> String {
    let mut output = BufReader::new(output);
    let mut last = String::new();
    let mut line = Vec::new();
    while matches!(
        output.by_ref().take(MAX_REASON as u64).read_until(b'\n', &mut line),
        Ok(length) if length > 0
    ) {
        let text = line
            .split(|byte| *byte == ESCAPE)
            .next()
            .unwrap_or_default();
        let text = String::from_utf8_lossy(text);
        if !text.trim().is_empty() {
            text.trim().clone_into(&mut last);
        }
        line.clear();
    }
    last
}

struct Started {
    child: Child,
    messages: JoinHandle<String>,
}

impl Started {
    fn failure(mut self, error: anyhow::Error) -> anyhow::Error {
        let _ = self.child.kill();
        let _ = self.child.wait();
        match self.messages.join() {
            Ok(message) if !message.is_empty() => anyhow::Error::msg(message),
            _ => error,
        }
    }
}

fn wait_until_ready(host: &mut Host) -> Result<()> {
    let reason = read_packet(&mut host.socket, MAX_REASON)
        .context("the license host stopped while it loaded the Cfx components")?;
    ensure!(
        reason.is_empty(),
        "the license host did not start: {}",
        String::from_utf8_lossy(&reason)
    );
    Ok(())
}

fn wait_for_license(host: &mut Host) -> Result<Vec<u8>> {
    let info = read_packet(&mut host.socket, MAX_REASON)
        .context("the license host stopped during the license check")?;
    ensure!(!info.is_empty(), "Cfx initialization failed");
    Ok(info)
}

fn authenticate(output: &mut File) -> Result<(Child, Host)> {
    let executable = std::env::current_exe()?;
    let directory = executable.parent().context("missing server directory")?;
    let started = Instant::now();
    verify(&directory.join("cfx"))?;
    let hash_time = started.elapsed();
    let mut command = original_host(directory, LICENSE_HOST)?;
    let listener = Listener::new()?;
    listener.pass_to(&mut command);
    let mut child = command
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start the license host")?;
    let errors = child.stderr.take().context("missing license host errors")?;
    let mut host = Host {
        socket: listener.accept(child.id())?,
    };
    let started = Started {
        child,
        messages: std::thread::spawn(move || last_message(errors)),
    };
    if let Err(error) = wait_until_ready(&mut host) {
        return Err(started.failure(error));
    }
    write_packet(output, BUILD.as_bytes())?;
    if crate::startup_profile::enabled() {
        write_packet(output, &(hash_time.as_micros() as u64).to_le_bytes())?;
    }
    match wait_for_license(&mut host) {
        Ok(info) => write_packet(output, &info)?,
        Err(error) => return Err(started.failure(error)),
    }
    Ok((started.child, host))
}

pub(crate) fn worker(requests: &OsStr) -> Result<()> {
    let mut requests = inherited(requests.to_str().context("invalid Cfx request socket")?)?;
    let mut output = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let scratch = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(std::env::current_dir()?)?;
    std::env::set_current_dir(scratch.path())?;
    fs::create_dir("assets")?;
    let (mut child, host) = match authenticate(&mut output) {
        Ok(started) => started,
        Err(error) => {
            let reason: String = format!("{error:#}").chars().take(1024).collect();
            write_packet(&mut output, &serde_json::to_vec(&json!({"error": reason}))?)?;
            return Err(error);
        }
    };
    drop(output);
    std::thread::Builder::new()
        .name("cfx-requests".into())
        .spawn(move || {
            let result = Runtime::new(host).serve(&mut requests);
            std::process::exit(i32::from(result.is_err()));
        })?;
    let status = child.wait()?;
    ensure!(status.success(), "the license host stopped ({status})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_of_cfx_is_read_from_between_the_console_lines() {
        let console = "\x1b[38;5;66m[ svadhesive] \x1b[0mAuthenticating server license key...\n";
        let refusal =
            "Could not authenticate server license key. The specified key does not exist.";
        for output in [
            format!("{console}{refusal}"),
            format!("noise\n{console}{refusal}{console}\n"),
        ] {
            assert_eq!(last_message(output.as_bytes()), refusal);
        }
        assert_eq!(last_message(console.as_bytes()), "");
    }

    #[test]
    fn changed_runtime_files_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let editable = root.path().join(EDITABLE);
        fs::create_dir_all(&editable).unwrap();
        fs::write(root.path().join("libCoreRT.so"), "original").unwrap();
        std::os::unix::fs::symlink("/missing", root.path().join("link")).unwrap();
        let reason = || verify(root.path()).unwrap_err().to_string();
        let original = reason();
        fs::write(editable.join("own.lua"), "edited").unwrap();
        assert_eq!(reason(), original);
        fs::write(root.path().join("libCoreRT.so"), "changed").unwrap();
        assert_ne!(reason(), original);
    }
}
