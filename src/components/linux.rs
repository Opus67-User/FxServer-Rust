use std::{
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::requests::{Bridge, Runtime};
use crate::escrow::{MAX_FILE, MAX_RESPONSE, isolated, read_packet, write_packet};

const HOST: &str = "escrow-host";

fn server_directory() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    Ok(executable
        .parent()
        .context("missing server directory")?
        .to_owned())
}

pub(crate) fn cfx_command(host: &str) -> Result<Command> {
    let directory = server_directory()?;
    let runtime = directory.join("cfx");
    let loader = runtime.join("ld-musl-x86_64.so.1");
    ensure!(
        loader.is_file(),
        "this needs the original Cfx runtime. Run ./start.sh --cfx once, it downloads the runtime"
    );
    let program = directory.join(host);
    ensure!(
        program.is_file(),
        "{host} is missing beside the server. Unpack the Linux package again"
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
        .arg(program);
    Ok(command)
}

struct Host(Mutex<UnixStream>);

impl Bridge for Host {
    fn invoke(&self, request: &Value, bytes: &mut [u8]) -> Result<Value> {
        let mut host = self.0.lock().unwrap_or_else(|error| error.into_inner());
        write_packet(&mut *host, &serde_json::to_vec(request)?)?;
        write_packet(&mut *host, bytes)?;
        let answer = read_packet(&mut *host, MAX_RESPONSE)?;
        let changed = read_packet(&mut *host, MAX_FILE)?;
        ensure!(
            !answer.is_empty() && changed.len() == bytes.len(),
            "Cfx resource request failed"
        );
        bytes.copy_from_slice(&changed);
        Ok(serde_json::from_slice(&answer)?)
    }
}

pub(crate) fn worker(requests: &Path) -> Result<()> {
    let mut requests = std::fs::File::from(OwnedFd::from(UnixStream::connect(requests)?));
    let scratch = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(std::env::current_dir()?)?;
    std::env::set_current_dir(scratch.path())?;
    std::fs::create_dir("assets")?;
    let socket = scratch.path().join("host");
    let listener = UnixListener::bind(&socket)?;
    let citizen = server_directory()?.join("cfx/citizen");
    let mut host = cfx_command(HOST)?
        .arg(&socket)
        .args(["+set", "citizen_dir"])
        .arg(format!("{}/", citizen.display()))
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .spawn()
        .context("starting the Cfx resource host")?;
    std::thread::Builder::new()
        .name("cfx-requests".into())
        .spawn(move || {
            let served = listener.accept().map_err(anyhow::Error::from);
            let result = served
                .and_then(|(host, _)| Runtime::new(Host(Mutex::new(host))).serve(&mut requests));
            std::process::exit(i32::from(result.is_err()));
        })?;
    let status = host.wait()?;
    ensure!(
        status.success(),
        "the Cfx resource host stopped with {status}"
    );
    Ok(())
}
