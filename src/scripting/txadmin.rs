use std::{
    ffi::OsString,
    fmt,
    net::SocketAddr,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, ensure};
use curl::easy::{Easy, List};
use mlua::Lua;
use serde_json::{Value, json};

use super::ScriptResources;
use crate::config::{SharedStartupState, StartupState, console_bool};

mod menu;

#[cfg(any(
    target_os = "linux",
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
pub(crate) fn password_request() -> Result<()> {
    use super::natives::passwords::{hash_password, verify_password};
    use std::io::{self, Read};

    #[derive(serde::Deserialize)]
    enum Request {
        Hash(String),
        Verify(String, String),
    }

    let mut input = zeroize::Zeroizing::new(Vec::new());
    io::stdin().take(16385).read_to_end(&mut input)?;
    ensure!(input.len() <= 16384, "Oversized txAdmin password request");
    let request = serde_json::from_slice(&input)
        .map_err(|_| anyhow::anyhow!("Invalid txAdmin password request"))?;
    let response = match request {
        Request::Hash(password) => json!(hash_password(password.as_bytes())?),
        Request::Verify(password, hash) => {
            json!(verify_password(password.as_bytes(), hash.as_bytes()).unwrap_or(false))
        }
    };
    serde_json::to_writer(io::stdout(), &response)?;
    Ok(())
}

pub(crate) fn warn_about_edits(state: &SharedStartupState) {
    let enabled = StartupState::read(state)
        .convar(b"sv_monitoreditwarning")
        .is_none_or(|value| console_bool(&String::from_utf8_lossy(value)));
    if enabled
        && let Some(warning) = edit_warning(
            std::env::var_os("FXSERVER_PANEL_EDITED").is_some(),
            std::env::var("FXSERVER_MENU_EDITS").ok().as_deref(),
        )
    {
        crate::console::error!("{warning}");
    }
}

fn edit_warning(panel_edited: bool, menu_edits: Option<&str>) -> Option<String> {
    let panel = panel_edited.then(|| "citizen/system_resources/monitor".to_owned());
    let menu = menu_edits
        .filter(|edits| !edits.is_empty())
        .map(|edits| format!("rust-resources/monitor ({edits})"));
    let changed: Vec<_> = panel.into_iter().chain(menu).collect();
    (!changed.is_empty()).then(|| {
        format!(
            "Warning: Monitor resource was edited! Changed in {}: {}",
            crate::portable::RUNTIME,
            changed.join(", ")
        )
    })
}

#[derive(Clone)]
pub(crate) struct Intercom(Arc<Settings>);

struct Settings {
    destination: SocketAddr,
    token: String,
    heartbeat_pending: AtomicBool,
    report_pending: AtomicBool,
    stats: Mutex<String>,
}

impl fmt::Debug for Intercom {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_tuple("Intercom")
            .field(&self.0.destination)
            .finish()
    }
}

struct Reply {
    status: u32,
    html: bool,
    body: Vec<u8>,
}

impl Intercom {
    pub(crate) fn from_args(args: &[OsString]) -> Option<Self> {
        let setting = |name: &str| {
            args.windows(3)
                .rev()
                .find(|group| group[0] == "+set" && group[1].eq_ignore_ascii_case(name))
                .and_then(|group| group[2].to_str())
        };
        if !setting("txAdminServerMode")?.eq_ignore_ascii_case("true") {
            return None;
        }
        let destination: SocketAddr = setting("txAdmin-luaComHost")?.parse().ok()?;
        let token = setting("txAdmin-luaComToken")?;
        if !destination.ip().is_loopback()
            || destination.port() == 0
            || token.is_empty()
            || token.chars().any(char::is_control)
            || token.len() > 1024
        {
            return None;
        }
        Some(Self(Arc::new(Settings {
            destination,
            token: token.to_owned(),
            heartbeat_pending: AtomicBool::new(false),
            report_pending: AtomicBool::new(false),
            stats: Mutex::new(r#"{"error":"no heartbeat received"}"#.into()),
        })))
    }

    pub(super) fn bind(&self, lua: &Lua, resources: &Rc<ScriptResources>) -> mlua::Result<()> {
        let connection = self.clone();
        let registry = Rc::downgrade(resources);
        let send = lua.create_function(move |_, action: String| {
            let Some(registry) = registry.upgrade() else {
                return Ok(None);
            };
            match action.as_str() {
                "monitor" => connection.submit(None),
                "resources" => connection.submit(Some(&registry)),
                "stats" => {
                    return Ok(Some(
                        connection
                            .0
                            .stats
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone(),
                    ));
                }
                _ => return Err(mlua::Error::runtime("Unsupported txAdmin request")),
            }
            Ok(None)
        })?;
        lua.globals().raw_set("__txAdminIntercom", send)
    }

    fn submit(&self, resources: Option<&ScriptResources>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let report = resources.is_some();
        if self.pending(report).swap(true, Ordering::AcqRel) {
            return;
        }
        let mut data = json!({"txAdminToken": self.0.token});
        let path = if let Some(registry) = resources {
            data["resources"] = resource_list(registry);
            "resources"
        } else {
            "monitor"
        };
        let request = self.clone();
        runtime.spawn_blocking(move || {
            if let Err(error) = request.post(path, data) {
                crate::console::error!("txAdmin {path} request failed: {error}");
            }
            request.pending(report).store(false, Ordering::Release);
        });
    }

    fn pending(&self, report: bool) -> &AtomicBool {
        if report {
            &self.0.report_pending
        } else {
            &self.0.heartbeat_pending
        }
    }

    fn join_payload(&self, name: &str, identifiers: &[String], tokens: &[String]) -> Value {
        json!({
            "txAdminToken": self.0.token,
            "playerName": name,
            "playerIds": identifiers,
            "playerHwids": tokens,
        })
    }

    pub(crate) async fn check_join(
        &self,
        name: &str,
        identifiers: &[String],
        tokens: &[String],
        progress: impl FnMut(String),
    ) -> Result<(), String> {
        if !identifiers.iter().any(|id| !id.starts_with("ip:")) {
            return Err("\n[txAdmin] Bans or whitelisting require a player identifier. Check sv_lan and signed admission.".into());
        }
        let payload = self.join_payload(name, identifiers, tokens);
        let body = join_attempts(Duration::from_secs(30), progress, || {
            let panel = self.clone();
            let payload = payload.clone();
            async move {
                let (status, body) = tokio::task::spawn_blocking(move || {
                    panel.request(
                        "/player/checkJoin",
                        List::new(),
                        Some(&serde_json::to_vec(&payload)?),
                    )
                })
                .await
                .ok()?
                .ok()?;
                (status == 200).then_some(body)
            }
        })
        .await;
        if let Some(body) = body
            && body["error"].is_null()
        {
            match body["allow"].as_bool() {
                Some(true) => return Ok(()),
                Some(false) => {
                    let reason = body["reason"]
                        .as_str()
                        .filter(|text| !text.is_empty() && !text.contains(&self.0.token))
                        .unwrap_or("[txAdmin] Connection refused.");
                    return Err(format!("\n{reason}"));
                }
                None => {}
            }
        }
        Err("\n[txAdmin] Failed to validate your banlist/whitelist status. Try again in a few minutes.".into())
    }

    fn post(&self, path: &str, data: Value) -> Result<()> {
        let (status, body) = self.request(
            &format!("/intercom/{path}"),
            List::new(),
            Some(&serde_json::to_vec(&data)?),
        )?;
        ensure!(status == 200, "unexpected HTTP status");
        ensure!(
            body.get("error")
                .is_none_or(|value| value != "invalid token"),
            "request rejected"
        );
        if path == "monitor" {
            let stats = if body["jwe"].is_string() && !body["$statsVersion"].is_null() {
                json!({"$statsVersion":body["$statsVersion"],"jwe":body["jwe"]})
            } else {
                json!({"error":"txAdmin statistics unavailable"})
            };
            *self.0.stats.lock().unwrap_or_else(|e| e.into_inner()) = stats.to_string();
        }
        Ok(())
    }

    fn request(&self, path: &str, headers: List, payload: Option<&[u8]>) -> Result<(u32, Value)> {
        let reply = self.request_bytes(path, headers, payload)?;
        Ok((reply.status, serde_json::from_slice(&reply.body)?))
    }

    fn request_bytes(
        &self,
        path: &str,
        mut headers: List,
        payload: Option<&[u8]>,
    ) -> Result<Reply> {
        let mut handle = Easy::new();
        handle.url(&format!("http://{}{path}", self.0.destination))?;
        handle.proxy("")?;
        handle.follow_location(false)?;
        let own = path == "/auth/self" || path.starts_with("/intercom/");
        handle.timeout(Duration::from_secs(match path {
            _ if own => 2,
            _ if path.starts_with("/socket.io/") => 45,
            _ => 30,
        }))?;
        headers.append("Content-Type: application/json")?;
        headers.append("Expect:")?;
        handle.http_headers(headers)?;
        if let Some(payload) = payload {
            handle.post_fields_copy(payload)?;
        }
        let limit = if own { 256 * 1024 } else { 2 * 1024 * 1024 };
        let mut response = Vec::new();
        {
            let mut transfer = handle.transfer();
            transfer.write_function(|chunk| {
                if response.len() + chunk.len() > limit {
                    return Ok(0);
                }
                response.extend_from_slice(chunk);
                Ok(chunk.len())
            })?;
            transfer.perform()?;
        }
        Ok(Reply {
            status: handle.response_code()?,
            html: handle
                .content_type()?
                .is_some_and(|kind| kind.starts_with("text/html")),
            body: response,
        })
    }
}

async fn join_attempts<F: Future<Output = Option<Value>>>(
    interval: Duration,
    mut progress: impl FnMut(String),
    mut request: impl FnMut() -> F,
) -> Option<Value> {
    let update = |n| format!("[txAdmin] Checking bans and whitelist ({n}/5)");
    progress(update(0));
    for attempt in 1..=5 {
        progress(update(attempt));
        let next = tokio::time::Instant::now() + interval;
        if let Some(body) = request().await {
            return Some(body);
        }
        tokio::time::sleep_until(next).await;
    }
    None
}

fn resource_list(resources: &ScriptResources) -> Value {
    let registry = resources.registry.borrow();
    let mut list = Vec::with_capacity(registry.entries.len());
    for name in registry.order.names() {
        let Some(resource) = registry.entries.get(name) else {
            continue;
        };
        let definition = &resource.definition;
        let path = if definition.system {
            "system_resources".to_owned()
        } else if definition.categories.is_empty() {
            "root".to_owned()
        } else {
            definition.categories.join("/")
        };
        let mut entry = json!({
            "name": name,
            "status": resource.status.state.get().as_str(),
            "path": path,
        });
        for field in ["author", "version", "description"] {
            if let Some(value) = definition.metadata.entries(field.as_bytes()).first() {
                entry[field] = Value::String(String::from_utf8_lossy(value).into_owned());
            }
        }
        list.push(entry);
    }
    Value::Array(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_warning_names_only_the_changed_folders() {
        assert_eq!(edit_warning(false, None), None);
        assert_eq!(edit_warning(false, Some("")), None);
        assert_eq!(
            edit_warning(true, None).unwrap(),
            format!(
                "Warning: Monitor resource was edited! Changed in {}: citizen/system_resources/monitor",
                crate::portable::RUNTIME
            )
        );
        assert!(
            edit_warning(true, Some("menu files"))
                .unwrap()
                .ends_with("monitor, rust-resources/monitor (menu files)")
        );
    }

    #[tokio::test]
    async fn validation_retries_transport_failures_but_stops_at_a_decision() {
        for (answers, count) in [(Some(true), 2), (Some(false), 2), (None, 5)] {
            let mut messages = Vec::new();
            let mut calls = 0;
            let result = join_attempts(
                Duration::ZERO,
                |message| messages.push(message),
                || {
                    calls += 1;
                    std::future::ready(
                        answers
                            .filter(|_| calls == 2)
                            .map(|allow| json!({"allow": allow})),
                    )
                },
            )
            .await;
            assert_eq!(calls, count);
            assert_eq!(result, answers.map(|allow| json!({"allow": allow})));
            assert_eq!(messages.len(), count + 1);
            for (n, message) in messages.iter().enumerate() {
                assert!(message.ends_with(&format!("({n}/5)")));
            }
        }
    }

    #[test]
    fn monitor_handles_moderation_and_scheduled_shutdown() -> mlua::Result<()> {
        let lua = Lua::new();
        super::super::json::register(&lua)?;
        lua.load(include_str!("../../tests/fixtures/monitor_actions.lua"))
            .exec()?;
        lua.load(include_str!("../../tools/portable/monitor/server.lua"))
            .exec()?;
        lua.load("checkActions()").exec()
    }

    #[test]
    fn restricts_the_intercom_to_explicit_local_monitor_settings() {
        let settings = |host, mode| {
            Intercom::from_args(
                &[
                    "+set",
                    "txAdminServerMode",
                    mode,
                    "+set",
                    "txAdmin-luaComHost",
                    host,
                    "+set",
                    "txAdmin-luaComToken",
                    "test-only-private",
                ]
                .map(OsString::from),
            )
        };
        for host in [
            "0.0.0.0:40120",
            "127.0.0.1:0",
            "127.0.0.1:80/api",
            "example.test:40120",
            "192.0.2.1:40120",
        ] {
            assert!(settings(host, "true").is_none());
        }
        assert!(settings("127.0.0.1:40120", "false").is_none());
        let client = settings("127.0.0.1:40120", "true").unwrap();
        let payload =
            client.join_payload("test", &["test:id".into()], &["one".into(), "two".into()]);
        assert_eq!(payload["playerHwids"], json!(["one", "two"]));
        assert_eq!(payload["playerIds"], json!(["test:id"]));
        assert!(!format!("{client:?}").contains("test-only-private"));
    }
}
