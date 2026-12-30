use std::{
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};

use super::{manifest::Manifest, remote::Process};
use crate::escrow::{CSHARP_PREFIX, isolated, read_packet, remove_abandoned_folders};

pub(super) fn assembly(path: &str) -> bool {
    path.ends_with(".net.dll")
}

pub(super) fn metadata(manifest: &Manifest, assemblies: Vec<String>) -> Vec<(String, String)> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let entries = manifest.all_entries().filter(|(key, _)| {
        !matches!(
            *key,
            b"server_script" | b"shared_script" | b"client_script" | b"file"
        )
    });
    entries
        .flat_map(|(key, values)| values.iter().map(move |value| (text(key), text(value))))
        .chain(
            assemblies
                .into_iter()
                .map(|path| ("server_script".to_owned(), path)),
        )
        .collect()
}

#[cfg(windows)]
fn host_executable() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let directory = executable.parent().context("missing server directory")?;
    let beside = cfg!(cfx_escrow_bridge).then(|| executable.clone());
    beside
        .into_iter()
        .chain([
            directory.join("txRuntime/FXServer.exe"),
            directory.join("escrowRuntime/fxserver-rust.exe"),
            directory.with_file_name("txRuntime").join("FXServer.exe"),
        ])
        .find(|path| path.is_file() && path.with_file_name("components.json").is_file())
        .context("C# needs the original Cfx runtime. Start FXServer.exe once without arguments, it downloads the runtime")
}

#[cfg(windows)]
fn host_command(scratch: &Path) -> Result<Command> {
    let mut command = isolated(&host_executable()?);
    command.arg("--cfx-csharp-worker").arg(scratch);
    Ok(command)
}

#[cfg(not(windows))]
fn host_command(_scratch: &Path) -> Result<Command> {
    let executable = std::env::current_exe()?;
    let directory = executable.parent().context("missing server directory")?;
    let runtime = directory.join("cfx");
    let loader = runtime.join("ld-musl-x86_64.so.1");
    ensure!(
        loader.is_file(),
        "C# needs the original Cfx runtime. Run ./start.sh --csharp once, it downloads the runtime"
    );
    let libraries = [
        runtime.clone(),
        runtime.join("lib"),
        runtime.join("usr-lib"),
    ];
    let mut command = isolated(&loader);
    command
        .arg("--library-path")
        .arg(std::env::join_paths(libraries)?)
        .arg("--")
        .arg(directory.join("csharp-host"));
    Ok(command)
}

pub(super) fn launch(root: &Path) -> Result<Process> {
    std::thread::spawn(|| remove_abandoned_folders(&std::env::temp_dir()));
    let scratch = tempfile::Builder::new().prefix(CSHARP_PREFIX).tempdir()?;
    let mut child = host_command(scratch.path())?
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting the C# host")?;
    let input = child.stdin.take().context("missing C# input")?;
    let output = child.stdout.take().context("missing C# output")?;
    let mut process = Process {
        child: Some(child),
        input: Box::new(input),
        output: BufReader::new(Box::new(output)),
        scratch: Some(scratch),
    };
    let failure = read_packet(&mut process.output, 8192).context("the C# host did not start")?;
    ensure!(
        failure.is_empty(),
        "the C# host did not start: {}",
        String::from_utf8_lossy(&failure)
    );
    Ok(process)
}
