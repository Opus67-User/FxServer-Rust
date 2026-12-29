use std::{fs, time::Duration};

use anyhow::Result;
use axum::{
    Router,
    body::Bytes,
    http::header::CONTENT_TYPE,
    routing::{get, post},
};
use tokio::{net::TcpListener, sync::mpsc, time::timeout};

use super::*;
use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

#[test]
fn only_a_retry_after_header_in_seconds_sets_a_pause() {
    let wait = |line: &str| wait_header(line.as_bytes()).map(|wait| wait.as_secs());
    assert_eq!(wait("Retry-After: 120\r\n"), Some(120));
    assert_eq!(wait("retry-after:7"), Some(7));
    assert_eq!(wait("Retry-After: 99999999999"), Some(3600));
    for other in ["Retry-After: soon", "Age: 120", "HTTP/1.1 429", ""] {
        assert_eq!(wait(other), None);
    }
}

#[tokio::test]
async fn a_renewed_registration_sends_the_port_of_this_server() -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0").await?;
    let register_url = format!("http://{}/register", server.local_addr()?);
    let (seen, mut ports) = mpsc::unbounded_channel();
    let answer = move |bytes: Bytes| {
        let body = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap();
        seen.send(body["port"].as_str().unwrap().to_owned())
            .unwrap();
        async { r#"{"host":"fixture.invalid"}"# }
    };
    tokio::spawn(async move {
        axum::serve(server, Router::new().route("/register", post(answer))).await
    });
    let registration = || Registration {
        nucleus_token: "fixture".into(),
        register_url: register_url.clone(),
        notices_url: String::new(),
    };
    let state = StartupState::new(&ServerConfig::default());
    registration().renew(&state).await;
    assert!(ports.try_recv().is_err());
    StartupState::write(&state).primary_tcp_port = Some(30200);
    registration().renew(&state).await;
    assert_eq!(ports.try_recv()?, "30200");
    assert!(ports.try_recv().is_err());
    Ok(())
}

#[tokio::test]
async fn registration_dispatches_lua_callback_and_targeted_notices() -> Result<()> {
    let traces = crate::structured_trace::capture();
    let notices = json!({
        "a_match": {
            "enabled": true,
            "rule": {"op": "And", "rules": [
                {"op": "Contains", "type": "ConVar", "key": "probe_text", "data": "needle"},
                {"op": "GreaterThan", "type": "ConVar", "key": "probe_count", "data": 10},
                {"op": "GreaterThanOrEquals", "type": "ConVar", "key": "probe_count", "data": 11},
                {"op": "LessThan", "type": "ConVar", "key": "probe_count", "data": 12},
                {"op": "LessThanOrEquals", "type": "ConVar", "key": "probe_count", "data": 11},
                {"op": "Contains", "type": "StartedResourceList", "data": "registration_probe"},
                {"op": "NullOrEmpty", "type": "ConVar", "key": "probe_empty"},
                {"op": "Equals", "type": "ConVar", "key": "web_baseUrl", "data": "fixture.invalid"},
                {"op": "Or", "rules": [
                    {"op": "Contains", "type": "StartedResourceList", "data": "stopped"},
                    {"op": "Not", "rule": {"op": "Equals", "type": "ConVar", "key": "probe_count", "data": 7}}
                ]}
            ]},
            "notice_lines": ["matching fixture"]
        },
        "b_stopped": {
            "enabled": true,
            "rule": {"op": "Contains", "type": "StartedResourceList", "data": "stopped"},
            "notice_lines": ["unexpected fixture"]
        },
        "c_alias": {
            "enabled": true,
            "rule": {"op": "Contains", "type": "StartedResourceList", "data": "registration_alias"},
            "notice_lines": ["unexpected fixture"]
        },
        "d_disabled": {
            "enabled": false,
            "rule": {"op": "And", "rules": []},
            "notice_lines": ["unexpected fixture"]
        },
        "e_wrong_value": {
            "enabled": true,
            "rule": {"op": "Equals", "type": "ConVar", "key": "probe_count", "data": "11"},
            "notice_lines": ["unexpected fixture"]
        },
        "z_done": {
            "enabled": true,
            "rule": {"op": "NullOrEmpty", "type": "ConVar", "key": "probe_unset"},
            "notice_lines": ["done fixture"]
        }
    });
    let server = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", server.local_addr()?);
    let provider = tokio::spawn(async move {
        axum::serve(
            server,
            Router::new()
                .route(
                    "/register",
                    post(|bytes: Bytes| async move {
                        assert_eq!(
                            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                            json!({
                                "token": "fixture-nucleus-token",
                                "port": "30200",
                                "ipOverride": "192.0.2.1",
                            })
                        );
                        (
                            [(CONTENT_TYPE, "application/json")],
                            r#"{"host":"fixture.invalid"}"#,
                        )
                    }),
                )
                .route(
                    "/notices",
                    get(move || async move {
                        ([(CONTENT_TYPE, "application/json")], notices.to_string())
                    }),
                ),
        )
        .await
    });
    assert!(Registration::with_credentials("".into(), "fixture-nucleus-token".into()).is_none());
    assert!(Registration::with_credentials("fixture-license-token".into(), "".into()).is_none());
    let registration = Registration {
        register_url: format!("{origin}/register"),
        notices_url: format!("{origin}/notices"),
        ..Registration::with_credentials(
            "fixture-license-token".into(),
            "fixture-nucleus-token".into(),
        )
        .unwrap()
    };

    let root = tempfile::tempdir()?;
    let listening = root.path().join("registration_probe");
    let stopped = root.path().join("stopped");
    fs::create_dir(&listening)?;
    fs::create_dir(&stopped)?;
    fs::write(
        stopped.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'",
    )?;
    fs::write(
        listening.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nprovide 'registration_alias'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        listening.join("probe.lua"),
        r##"
assert(GetConvar("web_baseUrl", "before") == "before")
SetConvar("web_baseUrl", "")
SetConvar("probe_text", "one needle two")
SetConvar("probe_count", "  +11tail")
SetConvar("probe_empty", "")
local calls = 0
AddEventHandler("_cfx_internal:nucleusConnected", function(...)
    calls = calls + 1
    assert(select("#", ...) == 1)
    assert(... == "https://fixture.invalid/")
    assert(GetConvar("web_baseUrl", "") == "fixture.invalid")
    SetConvar("fixture_callback", tostring(calls))
end)
RegisterConsoleListener(function(_, line)
    if line == "done fixture\n" then
        local buffer = GetConsoleBuffer()
        assert(buffer:find("^1-- [server notice: a_match]^7\nmatching fixture\n", 1, true))
        assert(not buffer:find("unexpected fixture", 1, true))
        assert(calls == 1)
        SetConvar("fixture_notices", "done")
    end
end)
"##,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = root.path().to_owned();
    config.start_resources.push("registration_probe".to_owned());
    let catalog = ResourceCatalog::discover(root.path())?;
    let state = StartupState::new(&config);
    StartupState::write(&state).set_convar(b"sv_listingIpOverride", b"192.0.2.1");
    let mut scripts =
        ScriptRuntime::start_with_state(&catalog, &config, state.clone(), None, None, None)?;
    let (events, mut incoming) = mpsc::channel(8);
    let registration = tokio::spawn(registration.run(30200, state.clone(), events));
    let (_commands, console) = mpsc::channel(1);
    let (output, _output) = mpsc::channel(1);

    let result = tokio::select! {
        reason = scripts.run(console, output, &mut incoming, mpsc::channel(1).1, |_| {}) => {
            anyhow::bail!("unexpected script runtime stop: {reason}");
        }
        result = timeout(Duration::from_secs(5), async {
            while StartupState::read(&state).convar(b"fixture_notices") != Some(b"done") {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }) => result,
    };
    provider.abort();
    result?;
    registration.await?;
    let registrations = traces
        .try_iter()
        .map(|record| serde_json::from_slice::<serde_json::Value>(&record).unwrap())
        .filter(|record| record["data"]["type"] == "nucleus_connected")
        .collect::<Vec<_>>();
    assert_eq!(registrations.len(), 1);
    assert_eq!(registrations[0]["channel"], "citizen-server-impl");
    assert_eq!(
        registrations[0]["data"],
        json!({
            "type": "nucleus_connected",
            "url": "https://fixture.invalid/"
        })
    );
    assert_eq!(
        StartupState::read(&state).convar(b"fixture_callback"),
        Some(b"1".as_slice())
    );
    Ok(())
}

#[test]
fn notice_nesting_limit_applies_only_to_evaluated_rules() -> Result<()> {
    let state = StartupState::new(&ServerConfig::default());
    let mut rule = json!({"op": "And", "rules": []});
    for _ in 0..10 {
        rule = json!({"op": "Not", "rule": rule});
    }
    let blob = json!({
        "short_circuit": {
            "enabled": true,
            "rule": {"op": "Or", "rules": [{"op": "And", "rules": []}, rule]},
            "notice_lines": ["match"]
        }
    });
    let mut printed = String::new();
    notices::process(
        blob.to_string().as_bytes(),
        &state,
        |_| false,
        |line| printed.push_str(line),
    )?;
    assert!(printed.ends_with("match\n"));
    let blob = json!({"too_deep": {"enabled": true, "rule": rule}});
    let error = notices::process(
        blob.to_string().as_bytes(),
        &state,
        |_| false,
        |_| unreachable!(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Maximum nesting level for notice rules was exceeded"
    );
    Ok(())
}
