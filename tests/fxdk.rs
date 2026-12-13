#![cfg(windows)]

use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    time::timeout,
};

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn send(pipe: &mut NamedPipeServer, message: Value) -> Result<()> {
    let packet = serde_json::to_vec(&message)?;
    pipe.write_u32_le(packet.len() as u32).await?;
    for chunk in packet.chunks(7) {
        pipe.write_all(chunk).await?;
    }
    Ok(())
}

async fn expect(pipe: &mut NamedPipeServer, expected: Value) -> Result<()> {
    let len = pipe.read_u32_le().await?;
    ensure!((1..=1048576).contains(&len));
    let mut buffer = vec![0; len as usize];
    pipe.read_exact(&mut buffer).await?;
    assert_eq!(serde_json::from_slice::<Value>(&buffer)?, expected);
    Ok(())
}

fn url(directory: &Path) -> String {
    format!(
        "file:///{}#fxdk_test",
        directory
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20")
    )
}

#[tokio::test]
async fn controls_discovered_resources_from_the_windows_sdk_pipe() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resource = root.join("resources/fxdk_test");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(resource.join("probe.lua"), "print('FXDK-TEST')")?;
    fs::write(root.join("server.toml"), "bind='127.0.0.1:0'")?;
    let suffix = format!("test-{:016x}", getrandom::u64().unwrap());
    let mut pipe = ServerOptions::new()
        .first_pipe_instance(true)
        .create(format!(r"\\.\pipe\cfx-fxdk-fxserver-ipc-{suffix}"))?;
    let mut server = Process(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .args(["-fxdk", &suffix])
            .current_dir(root)
            .stdin(Stdio::null())
            .spawn()?,
    );
    timeout(Duration::from_secs(12), async {
        pipe.connect().await?;
        send(&mut pipe, json!([3, "initDone", null])).await?;
        expect(&mut pipe, json!([3, "started", null])).await?;
        expect(&mut pipe, json!([3, "ready", null])).await?;
        let path = url(&resource);
        let invalid = url(root);
        send(&mut pipe, json!([0, "load", 1, [path, invalid]])).await?;
        expect(&mut pipe, json!([1,1,{(path):true,(invalid):false}])).await?;
        for (id, command, events) in [
            (2, "start", vec!["resource-start"]),
            (3, "restart", vec!["resource-stop", "resource-start"]),
            (4, "stop", vec!["resource-stop"]),
        ] {
            send(&mut pipe, json!([0, command, id, "fxdk_test"])).await?;
            for event in events {
                expect(&mut pipe, json!([3, event, "fxdk_test"])).await?;
            }
            expect(&mut pipe, json!([1, id, true])).await?;
        }
        send(&mut pipe, json!([0, "start", 5, "unknown_fixture"])).await?;
        expect(&mut pipe, json!([2, 5, "resource is not loaded"])).await?;
        send(&mut pipe, json!([0, "unload", 6, ["fxdk_test"]])).await?;
        expect(&mut pipe, json!([1, 6, null])).await?;
        send(&mut pipe, json!([0, "start", 7, "fxdk_test"])).await?;
        expect(&mut pipe, json!([2, 7, "resource is not loaded"])).await?;
        send(&mut pipe, json!([3, "cmd", "quit"])).await?;
        loop {
            if let Some(status) = server.0.try_wait()? {
                ensure!(status.success());
                return anyhow::Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await??;
    Ok(())
}
