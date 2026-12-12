use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::{
    MAX_SOURCE_BYTES, ResourceDefinition, ScriptResources, resolve_file, startup_script_paths,
};
use crate::config::ManagedConfig;

pub(super) fn digest(image: &[u8]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(image) {
        write!(hash, "{byte:02x}").unwrap();
    }
    hash
}

pub(super) fn assembly(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".net.dll")
}

pub(super) fn start(
    config: Option<&ManagedConfig>,
    name: &str,
    definition: &ResourceDefinition,
    resources: &ScriptResources,
) -> Result<Option<Host>> {
    let mut selected = None;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        let dll = script.to_ascii_lowercase().ends_with(".dll");
        if !dll && (!script.contains(['*', '?']) || script.ends_with(".lua")) {
            continue;
        }
        ensure!(
            !dll || assembly(script),
            "unsupported managed server runtime script {script}"
        );
        let (root, paths) = startup_script_paths(resources, &definition.root, script)?;
        ensure!(!dll || !paths.is_empty(), "no assemblies matched {script}");
        for relative in paths {
            if !assembly(&relative.to_string_lossy()) {
                continue;
            }
            ensure!(
                definition.metadata.entries(b"mono_rt2").is_empty(),
                "mono_rt2 is unsupported"
            );
            let config = config.with_context(|| {
                format!("resource {name} requires the managed server runtime ({script})")
            })?;
            let hash = config
                .assemblies
                .get(name)
                .with_context(|| format!("no trusted assembly configured for {name}"))?;
            ensure!(
                selected.is_none(),
                "only one managed assembly per resource is supported"
            );
            ensure!(!script.starts_with('@'), "managed assemblies must be local");
            let path = resolve_file(&root, &root.join(&relative))?;
            ensure!(path.is_file(), "expected a managed assembly file");
            let mut image = Vec::new();
            File::open(&path)?
                .take(MAX_SOURCE_BYTES + 1)
                .read_to_end(&mut image)?;
            ensure!(
                image.len() as u64 <= MAX_SOURCE_BYTES,
                "managed assembly exceeds {MAX_SOURCE_BYTES} bytes"
            );
            ensure!(
                digest(&image).eq_ignore_ascii_case(hash),
                "untrusted assembly for {name}"
            );
            selected = Some((&config.host, image));
        }
    }
    let Some((executable, image)) = selected else {
        return Ok(None);
    };
    let (host, log) = Host::launch(executable, image)?;
    for line in log.lines() {
        println!("[script:{name}] {line}");
    }
    Ok(Some(host))
}

pub(super) struct Host(Child);

impl Host {
    pub(super) fn launch(executable: &Path, image: Vec<u8>) -> Result<(Self, String)> {
        ensure!(executable.is_absolute(), "managed host must be absolute");
        let mut command = Command::new(executable);
        command.env_clear();
        #[cfg(windows)]
        command.env(
            "SystemRoot",
            std::env::var_os("SystemRoot").context("missing Windows system root")?,
        );
        let mut host = Self(
            command
                .current_dir(
                    executable
                        .parent()
                        .context("missing managed host directory")?,
                )
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("could not launch managed host")?,
        );
        let mut input = host.0.stdin.take().context("missing managed input")?;
        let output = host.0.stdout.take().context("missing managed output")?;
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new().spawn(move || {
            let handshake = || -> Result<_> {
                input.write_all(&(image.len() as u32).to_le_bytes())?;
                input.write_all(&image)?;
                let mut reply = String::new();
                BufReader::new(output.take(65536)).read_line(&mut reply)?;
                let encoded = reply
                    .trim_end_matches(['\r', '\n'])
                    .strip_prefix("OK ")
                    .with_context(|| format!("managed startup failed: {}", reply.trim()))?;
                Ok((input, String::from_utf8(STANDARD.decode(encoded)?)?))
            };
            let _ = sender.send(handshake());
        })?;
        let (input, log) = receiver
            .recv_timeout(Duration::from_secs(5))
            .context("managed startup did not complete")??;
        host.0.stdin = Some(input);
        Ok((host, log))
    }

    pub(super) fn exited(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
