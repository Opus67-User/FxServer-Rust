use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use super::{ResourceDefinition, ScriptResources, read_source, resolve_file, startup_script_paths};

pub(super) struct Host(Child);

pub(super) fn javascript(path: &str) -> bool {
    [".js", ".cjs", ".mjs"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

pub(super) fn check_runtime(enabled: bool, name: &str, system: bool, script: &str) -> Result<()> {
    let kind = if system {
        "system resource"
    } else {
        "resource"
    };
    ensure!(
        !script.ends_with(".dll"),
        "{kind} {name} requires the managed server runtime ({script})"
    );
    if javascript(script) {
        ensure!(
            enabled,
            "{kind} {name} requires the JavaScript server runtime ({script})"
        );
        ensure!(
            script.ends_with(".js"),
            "unsupported Node module format: {script}"
        );
    }
    Ok(())
}

pub(super) fn start(
    executable: Option<&Path>,
    name: &str,
    definition: &ResourceDefinition,
    resources: &ScriptResources,
) -> Result<Option<Host>> {
    let mut scripts = Vec::new();
    let mut bytes = 0;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        if script.ends_with(".lua") || (!javascript(script) && !script.contains(['*', '?'])) {
            continue;
        }
        let (root, paths) = startup_script_paths(resources, &definition.root, script)?;
        ensure!(
            !javascript(script) || !paths.is_empty(),
            "no scripts matched {script}"
        );
        for relative in paths {
            let filename = relative.to_string_lossy();
            if script.contains(['*', '?']) {
                check_runtime(executable.is_some(), name, definition.system, &filename)?;
            }
            if !javascript(&filename) {
                continue;
            }
            let file = resolve_file(&root, &root.join(&relative))?;
            let source = read_source(&file, "JavaScript")?;
            bytes += source.len();
            ensure!(
                bytes <= 8 * 1024 * 1024 && scripts.len() < 256,
                "JavaScript resource source limit exceeded"
            );
            scripts.push((
                filename.into_owned(),
                String::from_utf8(source).context("JavaScript must be UTF-8")?,
            ));
        }
    }
    if scripts.is_empty() {
        return Ok(None);
    }
    let input = serde_json::to_vec(&(name, scripts))?;
    let executable = executable.context("missing node_executable")?;
    ensure!(executable.is_absolute(), "node_executable must be absolute");
    let mut command = Command::new(executable);
    command.env_clear();
    #[cfg(windows)]
    command.env(
        "SystemRoot",
        std::env::var_os("SystemRoot").context("missing Windows system root")?,
    );
    let mut host = Host(
        command
            .args([
                "--permission",
                "--max-old-space-size=64",
                "--no-addons",
                "-e",
                include_str!("node.js"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("could not launch Node")?,
    );
    let mut stdin = host.0.stdin.take().context("missing Node input")?;
    let mut stdout = host.0.stdout.take().context("missing Node output")?;
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new().spawn(move || {
        let result = (|| -> Result<_> {
            stdin.write_all(&input)?;
            stdin.write_all(b"\n")?;
            let mut response = [0];
            stdout
                .read_exact(&mut response)
                .context("Node failed during startup")?;
            ensure!(response == *b"1", "unexpected Node response");
            Ok(stdin)
        })();
        let _ = sender.send(result);
    })?;
    host.0.stdin = Some(
        receiver
            .recv_timeout(Duration::from_secs(5))
            .context("waiting for Node startup")??,
    );
    Ok(Some(host))
}

impl Host {
    pub(super) fn exited(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if self.0.stdin.take().is_some() {
            let deadline = Instant::now() + Duration::from_millis(250);
            while Instant::now() < deadline {
                if self.exited() {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
