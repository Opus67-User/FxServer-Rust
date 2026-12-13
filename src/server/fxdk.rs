use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::{mpsc, oneshot},
};

use crate::{config::ServerConfig, scripting::CommandRequest};

pub(crate) enum Action {
    Load(String),
    Start,
    Restart,
    Stop,
}

#[derive(Default)]
pub(crate) struct Transition {
    pub(crate) started: bool,
    pub(crate) stopped: bool,
    pub(crate) success: bool,
}

pub(crate) struct Control {
    pub(crate) name: String,
    pub(crate) action: Action,
    pub(crate) reply: oneshot::Sender<Transition>,
}

pub(crate) fn configuration(suffix: &OsStr) -> Result<ServerConfig> {
    let suffix = suffix.to_str().context("invalid FxDK pipe suffix")?;
    ensure!(
        !suffix.is_empty()
            && suffix.len() <= 128
            && suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)),
        "invalid FxDK pipe suffix"
    );
    let mut args = Vec::<OsString>::new();
    if Path::new("server.toml").try_exists()? {
        args.push("server.toml".into());
    }
    for (name, value) in [
        ("sv_fxdkMode", "1"),
        ("sv_fxdkServerMode", "1"),
        ("svgui_disable", "1"),
        ("sv_lan", "1"),
        ("sv_maxclients", "2"),
    ] {
        args.extend([OsString::from("+set"), name.into(), value.into()]);
    }
    let mut config = ServerConfig::load_args(&args, None)?;
    ensure!(
        config.bind.ip().is_loopback()
            && config
                .tcp_endpoints
                .iter()
                .chain(&config.udp_endpoints)
                .all(|address| address.ip().is_loopback()),
        "FxDK requires loopback listeners"
    );
    config.fxdk_pipe = Some(format!(r"\\.\pipe\cfx-fxdk-fxserver-ipc-{suffix}"));
    Ok(config)
}

async fn read(pipe: &mut NamedPipeClient) -> Result<Value> {
    let len = pipe.read_u32_le().await?;
    ensure!((1..=1048576).contains(&len), "invalid FxDK message length");
    let mut data = vec![0; len as usize];
    pipe.read_exact(&mut data).await?;
    Ok(serde_json::from_slice(&data)?)
}

async fn send(pipe: &mut NamedPipeClient, packet: Value) -> Result<()> {
    let data = serde_json::to_vec(&packet)?;
    pipe.write_u32_le(u32::try_from(data.len())?).await?;
    pipe.write_all(&data).await?;
    Ok(())
}

pub(super) async fn connect(config: &ServerConfig) -> Result<Option<NamedPipeClient>> {
    let Some(path) = &config.fxdk_pipe else {
        return Ok(None);
    };
    let mut pipe = ClientOptions::new()
        .open(path)
        .context("opening FxDK IPC")?;
    let message = read(&mut pipe).await?;
    ensure!(
        message[0] == 3 && message[1] == "initDone",
        "expected FxDK initDone event"
    );
    Ok(Some(pipe))
}

pub(super) async fn launch(
    mut pipe: NamedPipeClient,
    commands: mpsc::Sender<CommandRequest>,
) -> Result<()> {
    send(&mut pipe, json!([3, "started", null])).await?;
    send(&mut pipe, json!([3, "ready", null])).await?;
    tokio::spawn(async move {
        if let Err(error) = process(&mut pipe, &commands).await {
            eprintln!("FxDK IPC ended: {error:#}");
            let _ = commands.send(CommandRequest::Terminal("quit".into())).await;
        }
    });
    Ok(())
}

async fn control(
    pipe: &mut NamedPipeClient,
    commands: &mpsc::Sender<CommandRequest>,
    name: &str,
    action: Action,
) -> Result<bool> {
    let (reply, response) = oneshot::channel();
    commands
        .send(CommandRequest::Fxdk(Control {
            name: name.into(),
            action,
            reply,
        }))
        .await
        .context("sending FxDK request")?;
    let result = response.await?;
    if result.stopped {
        send(pipe, json!([3, "resource-stop", name])).await?;
    }
    if result.started {
        send(pipe, json!([3, "resource-start", name])).await?;
    }
    Ok(result.success)
}

fn resource_url(url: &str) -> Option<(&str, String)> {
    let (path, name) = url.strip_prefix("file:///")?.split_once('#')?;
    if name.is_empty() || path.contains(['&', '=', '?']) {
        return None;
    }
    let escaped = path.replace('+', "%2B");
    let (decoded, _) = form_urlencoded::parse(escaped.as_bytes()).next()?;
    Some((name, decoded.replace('/', r"\")))
}

async fn process(
    pipe: &mut NamedPipeClient,
    commands: &mpsc::Sender<CommandRequest>,
) -> Result<()> {
    let mut loaded = HashSet::new();
    loop {
        let message = read(pipe).await?;
        if message[0] == 3 && message[1] == "cmd" {
            let line = message[2].as_str().context("expected FxDK command")?;
            commands
                .send(CommandRequest::Terminal(line.into()))
                .await
                .context("sending FxDK console input")?;
            if line.trim().eq_ignore_ascii_case("quit") {
                return Ok(());
            }
            continue;
        }
        ensure!(
            message[0] == 0 && message.as_array().is_some_and(|items| items.len() == 4),
            "invalid FxDK RPC"
        );
        let procedure = message[1].as_str().context("expected FxDK method")?;
        let id = u32::try_from(message[2].as_u64().context("expected FxDK call ID")?)?;
        let payload = &message[3];
        let response = match procedure {
            "load" | "unload" => {
                let Some(items) = payload.as_array() else {
                    send(pipe, json!([2, id, "payload must be an array"])).await?;
                    continue;
                };
                let mut results = Value::Null;
                for item in items {
                    let item = item.as_str().context("expected FxDK resource string")?;
                    if procedure == "load" {
                        let Some((name, path)) = resource_url(item) else {
                            results[item] = json!(false);
                            continue;
                        };
                        let success = control(pipe, commands, name, Action::Load(path)).await?;
                        if success {
                            loaded.insert(name.to_owned());
                        }
                        results[item] = json!(success);
                    } else if loaded.remove(item) {
                        control(pipe, commands, item, Action::Stop).await?;
                    }
                }
                json!([1, id, results])
            }
            "start" | "restart" | "stop" => {
                let names = match payload {
                    Value::Array(names) => names.as_slice(),
                    Value::String(_) => std::slice::from_ref(payload),
                    _ => {
                        send(
                            pipe,
                            json!([2, id, "Payload must be a string or array of strings"]),
                        )
                        .await?;
                        continue;
                    }
                };
                let mut results = Vec::new();
                for name in names {
                    let name = name.as_str().context("expected FxDK resource name")?;
                    let result = if loaded.contains(name) {
                        let action = match procedure {
                            "start" => Action::Start,
                            "restart" => Action::Restart,
                            _ => Action::Stop,
                        };
                        json!(control(pipe, commands, name, action).await?)
                    } else {
                        json!("resource is not loaded")
                    };
                    results.push(json!([name, result]));
                }
                if payload.is_string() {
                    let result = &results[0][1];
                    json!([if result.is_boolean() { 1 } else { 2 }, id, result])
                } else {
                    json!([1, id, results])
                }
            }
            _ => json!([2, id, "unsupported FxDK method"]),
        };
        send(pipe, response).await?;
    }
}
