use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn resource(resources: &Path, path: &str, script: &str) -> Result<()> {
    let path = resources.join(path);
    fs::create_dir_all(&path)?;
    fs::write(
        path.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(path.join("probe.lua"), script)?;
    Ok(())
}

fn wait_for_log(
    server: &mut Server,
    path: &Path,
    predicate: impl Fn(&str) -> bool,
) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let log = String::from_utf8_lossy(&fs::read(path)?).into_owned();
        if predicate(&log) {
            return Ok(log);
        }
        ensure!(
            server.0.try_wait()?.is_none() && Instant::now() < deadline,
            "server did not reach expected lifecycle state:\n{log}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn list_resources(address: SocketAddr) -> Result<Vec<String>> {
    let mut connection = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
    connection.set_read_timeout(Some(Duration::from_secs(3)))?;
    connection.write_all(
        b"GET /info.json HTTP/1.1\r\nHost: rockstargames.com\r\nConnection: close\r\n\r\n",
    )?;
    let mut response = String::new();
    connection.read_to_string(&mut response)?;
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .context("HTTP response has no body")?;
    ensure!(
        headers.starts_with("HTTP/1.1 200 OK"),
        "status failed: {headers}"
    );
    let info: Value = serde_json::from_str(body)?;
    Ok(serde_json::from_value(info["resources"].clone())?)
}

fn launch(root: &Path) -> Result<(Server, ChildStdin)> {
    launch_with_args(root, &[])
}

fn launch_with_args(root: &Path, args: &[&str]) -> Result<(Server, ChildStdin)> {
    launch_with_env(root, args, &[])
}

fn launch_with_env(
    root: &Path,
    args: &[&str],
    vars: &[(&str, &str)],
) -> Result<(Server, ChildStdin)> {
    let log = File::create(root.join("server.log"))?;
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(root.join("server.toml"))
            .args(args)
            .envs(vars.iter().copied())
            .env_remove("NO_COLOR")
            .env("COLUMNS", "80")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let input = server.0.stdin.take().context("missing console input")?;
    Ok((server, input))
}

fn copy_fixture(source: &Path, target: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    for item in fs::read_dir(source)? {
        let item = item?;
        let path = target.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy_fixture(&item.path(), &path)?;
        } else {
            fs::copy(item.path(), path)?;
        }
    }
    Ok(())
}

fn check_stock_fixture(fixture: &str, with_node: bool) -> Result<()> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(fixture);
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let mut config = "bind = '127.0.0.1:0'\n".to_string();
    if with_node {
        let path = std::env::var("NODE_EXECUTABLE")?;
        config.push_str(&format!(
            "node_executable = {}\n",
            toml::Value::String(path)
        ));
    }
    fs::write(root.join("server.toml"), config)?;
    fs::copy(source.join("server.cfg"), root.join("server.cfg"))?;
    for entry in fs::read_dir(&source)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            copy_fixture(
                &entry.path(),
                &root.join("resources").join(entry.file_name()),
            )?;
        }
    }
    let (mut server, mut input) = launch_with_args(root, &["+exec", "server.cfg"])?;
    let log = wait_for_log(&mut server, &root.join("server.log"), |log| {
        log.contains("CHECK|DONE")
    })?;
    writeln!(input, "quit")?;
    let actual: Vec<_> = log
        .lines()
        .map(|line| line.split_once("] ").map_or(line, |(_, record)| record))
        .filter(|line| line.starts_with("CHECK|"))
        .collect();
    let expected = fs::read_to_string(source.join("expected.txt"))?;
    assert_eq!(actual, expected.lines().collect::<Vec<_>>(), "{log}");
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_logs_before_startup_failure() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let probe = root.join("resources/probe");
    fs::create_dir_all(&probe)?;
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!("bind = '127.0.0.1:0'\nnode_executable = {node}\n"),
    )?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.js'",
    )?;
    fs::write(
        probe.join("probe.js"),
        "console.warn('before-' + (20 + 22));\nconsole.error('failure-' + (21 + 22));\nthrow Error('probe aborted');",
    )?;
    let (mut server, _input) = launch_with_args(root, &["+ensure", "probe"])?;
    let log = wait_for_log(&mut server, &root.join("server.log"), |log| {
        log.contains("Failed to load script probe.js.")
    })?;
    assert!(
        log.contains("Error loading script probe.js in resource probe: Error: probe aborted"),
        "{log}"
    );
    assert!(!log.contains("waiting for Node response"), "{log}");
    for line in ["[WARN] [probe] before-42", "[ERROR] [probe] failure-43"] {
        assert_eq!(log.matches(line).count(), 1, "{log}");
    }
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_awaits_concurrent_exports_and_recovers_from_rejection() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!("bind = '127.0.0.1:0'\nnode_executable = {node}\n"),
    )?;
    for (name, script) in [
        (
            "provider",
            r#"
            exports('work', (value, delay) => new Promise((resolve, reject) => {
                setTimeout(() => value === -1 ? reject(Error('rejected')) : resolve(value), delay);
            }));
            exports('simple', value => value);
            "#,
        ),
        (
            "consumer",
            r#"
            setTimeout(async () => {
                const db = exports.provider;
                db.work(-1, 0);
                if (db.simple(false) !== false || db.simple(0) !== 0 || db.simple(null) !== null) throw Error('sync');
                const results = await Promise.allSettled([
                    db.work(42, 18), db.work(-1, 1), db.work(false, 12), db.work(0, 0), db.work(null, 5)
                ]);
                const values = results.map(({value, status}) => status === 'rejected' ? 'ERR' : value);
                console.log('RESULTS|' + JSON.stringify(values) + '|' + await db.work(77, 0));
            }, 0);
            "#,
        ),
    ] {
        let resource = root.join("resources").join(name);
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.js'",
        )?;
        fs::write(resource.join("test.js"), script)?;
    }
    let (mut server, _input) =
        launch_with_args(root, &["+ensure", "provider", "+ensure", "consumer"])?;
    let log = wait_for_log(&mut server, &root.join("server.log"), |log| {
        log.contains("RESULTS|")
    })?;
    assert!(
        log.contains(r#"RESULTS|[42,"ERR",false,0,null]|77"#),
        "{log}"
    );
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_bridge() -> Result<()> {
    check_stock_fixture("node_bridge", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_modules() -> Result<()> {
    check_stock_fixture("node_packages", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_pending_callback() -> Result<()> {
    check_stock_fixture("node_pending", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_extended() -> Result<()> {
    check_stock_fixture("node_extended", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_graph() -> Result<()> {
    check_stock_fixture("node_graph", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_direct_scripts() -> Result<()> {
    check_stock_fixture("node_direct", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_nested() -> Result<()> {
    check_stock_fixture("node_nested", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_stock_contract() -> Result<()> {
    check_stock_fixture("node_contract", true)
}

#[test]
#[cfg(windows)]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn configured_node_permissions_match_stock() -> Result<()> {
    check_stock_fixture("node_permissions", true)
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_child_output_matches_stock() -> Result<()> {
    check_stock_fixture("node_child_output", true)
}

#[test]
fn configured_filesystem_permissions_match_stock() -> Result<()> {
    check_stock_fixture("resource_grants", false)
}

#[test]
fn extended_resource_libraries() -> Result<()> {
    check_stock_fixture("host_libraries", false)
}

#[test]
fn resource_traceback_matches_stock() -> Result<()> {
    check_stock_fixture("traceback", false)
}

#[test]
fn overlapping_resource_streams_match_stock() -> Result<()> {
    check_stock_fixture("mount_overlap", false)
}

#[test]
fn virtual_resource_files_match_stock() -> Result<()> {
    check_stock_fixture("resource_io", false)
}

#[test]
fn startup_state_bags_match_stock() -> Result<()> {
    check_stock_fixture("startup_bags", false)
}

fn listener(log: &str) -> Result<SocketAddr> {
    Ok(log
        .lines()
        .find_map(|line| {
            line.split_once("HTTP status listening on http://")
                .map(|(_, address)| address)
        })
        .and_then(|line| line.split_whitespace().next())
        .context("missing listener address")?
        .parse()?)
}

fn intercom_request(listener: &TcpListener, route: &str, response: &str) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let stream = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                ensure!(Instant::now() < deadline, "no request to {route}");
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error.into()),
        }
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new(stream);
    let mut lines = reader.by_ref().lines();
    assert_eq!(
        lines.next().context("missing request line")??,
        format!("POST {route} HTTP/1.1")
    );
    let mut length = 0;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = size.trim().parse::<usize>()?;
        }
    }
    ensure!((1..=65536).contains(&length), "unexpected request size");
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    write!(
        reader.get_mut(),
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
        response.len()
    )?;
    let value: Value = serde_json::from_slice(&body)?;
    assert_eq!(value["txAdminToken"], "test-only-private");
    Ok(value)
}

fn client_request(address: SocketAddr, body: &str) -> Result<String> {
    let mut connection = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    connection.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        connection,
        "POST /client HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut reply = String::new();
    connection.read_to_string(&mut reply)?;
    let (_, body) = reply
        .split_once("\r\n\r\n")
        .context("missing client response")?;
    Ok(body.to_owned())
}

#[test]
fn txadmin_and_framework_must_both_allow_a_signed_join() -> Result<()> {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/audit-ticket.json"))?;
    for (response, name, rejection) in [
        (
            r#"{"allow":false,"reason":"Panel denied"}"#,
            "Probe",
            Some("Panel denied"),
        ),
        (r#"{"allow":"yes"}"#, "Probe", Some("Failed to validate")),
        (r#"{"allow":true}"#, "Blocked", Some("Framework denied")),
        (r#"{"allow":true}"#, "Probe", None),
    ] {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let http = TcpListener::bind("127.0.0.1:0")?;
        http.set_nonblocking(true)?;
        let panel = http.local_addr()?.to_string();
        let address = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        resource(
            &root.join("resources"),
            "framework",
            r#"
            AddEventHandler("playerConnecting", function(name, _, d)
                d.defer()
                Wait(0)
                if name == "Blocked" then return d.done("Framework denied") end
                d.handover({checked=true})
                d.done()
            end)
            "#,
        )?;
        fs::write(
            root.join("server.toml"),
            format!(
                "bind = '{address}'\nlocal_game = true\nstart_resources = ['framework']\n[convars]\nsv_lan = 'false'\n"
            ),
        )?;
        let (mut server, _input) = launch_with_env(
            root,
            &[
                "+set",
                "txAdminServerMode",
                "true",
                "+set",
                "txAdmin-luaComHost",
                &panel,
                "+set",
                "txAdmin-luaComToken",
                "test-only-private",
                "+set",
                "txAdmin-checkPlayerJoin",
                "true",
            ],
            &[
                ("CFX_SERVER_ID", "fixture"),
                ("CFX_TICKET_PUBLIC_KEY", fixture["key"].as_str().unwrap()),
            ],
        )?;
        wait_for_log(&mut server, &root.join("server.log"), |log| {
            log.contains("FxServer-Rust")
        })?;
        let form = form_urlencoded::Serializer::new(format!(
            "method=initConnect&protocol=12&name={name}&guid=42&identifiers=steam%3Aforged&playerHwids=forged&tokens=forged"
        ))
        .append_pair("cfxTicket2", fixture["linked"].as_str().unwrap())
        .finish();
        let (payload, reply) = thread::scope(|scope| -> Result<_> {
            let request = scope.spawn(|| intercom_request(&http, "/player/checkJoin", response));
            let reply = client_request(address, &form)?;
            Ok((request.join().unwrap()?, reply))
        })?;
        assert_eq!(payload["playerName"], name);
        assert_eq!(payload["playerHwids"], serde_json::json!([]));
        let ids = payload["playerIds"].as_array().unwrap();
        assert_eq!(ids.len(), 3);
        assert!(!ids.contains(&Value::from("steam:forged")));
        assert!(ids.contains(&Value::from("ip:127.0.0.1")));
        assert!(!reply.contains("test-only-private"));
        let progress: Vec<Value> = reply
            .lines()
            .take(2)
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        assert_eq!(progress.len(), 2);
        for (attempt, frame) in progress.iter().enumerate() {
            assert_eq!(frame["deferVersion"], 2);
            assert!(frame["token"].is_null());
            assert!(
                frame["message"]
                    .as_str()
                    .unwrap()
                    .ends_with(&format!("({attempt}/5)"))
            );
        }
        let last: Value = serde_json::from_str(reply.lines().last().context("missing outcome")?)?;
        if let Some(reason) = rejection {
            assert!(
                last["error"]
                    .as_str()
                    .is_some_and(|text| text.contains(reason)),
                "{reply}"
            );
            assert!(last["token"].is_null());
        } else {
            assert!(last["token"].is_string());
            assert_eq!(last["handover"]["checked"], true);
        }
    }
    Ok(())
}

#[test]
fn monitor_reports_lifecycle_and_receives_console_events_without_sharing_credentials() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let resources = root.join("resources");
    resource(
        &root.join("system_resources"),
        "monitor",
        include_str!("../tools/portable/monitor/server.lua"),
    )?;
    resource(&resources, "[addons]/[ox]/nested_probe", "")?;
    resource(
        &resources,
        "probe",
        r#"
        assert(__txAdminIntercom == nil)
        assert(GetConvar("txAdmin-luaComToken", "hidden") == "hidden")
        AddEventHandler("txAdmin:events:announcement", function(data)
            print("PANEL|message|" .. data.message)
        end)
        AddEventHandler("txAdmin:events:scheduledRestart", function(data)
            print("PANEL|countdown|" .. data.secondsRemaining)
        end)
        AddEventHandler("txAdmin:events:serverShuttingDown", function(data)
            print("PANEL|shutdown|" .. data.message)
        end)
        ExecuteCommand('txaEvent "announcement" "{\\"message\\":\\"forbidden\\"}"')
        print("PANEL|probe")
        print("^2PANEL|color", "across arguments^7")
        assert(GetConsoleBuffer():find("^2PANEL|color\tacross arguments^7", 1, true))
        print("PANEL|buffer|raw")
    "#,
    )?;
    let http = TcpListener::bind("127.0.0.1:0")?;
    let server_address = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '{server_address}'\nlocal_game = true\nsystem_resources_dir = 'system_resources'\n\
         start_resources = ['monitor', 'probe']\n"
        ),
    )?;
    http.set_nonblocking(true)?;
    let address = http.local_addr()?.to_string();
    let (mut server, mut input) = launch_with_args(
        root,
        &[
            "+set",
            "txAdminServerMode",
            "true",
            "+set",
            "txAdmin-luaComHost",
            &address,
            "+set",
            "txAdmin-luaComToken",
            "test-only-private",
        ],
    )?;
    let log_file = root.join("server.log");
    let log = wait_for_log(&mut server, &log_file, |log| {
        log.contains("PANEL|buffer|raw") && log.contains("FxServer-Rust")
    })?;
    assert!(log.contains("[        script:probe] \x1b[0mPANEL|probe"));
    assert!(!log.contains("READY TO JOIN") && !log.contains("F I V E M"));
    assert!(log.contains("2\x1b[0m resources started"));
    assert!(!log.contains("Fog of War  ") && !log.contains("\x1b[0m slot"));
    assert!(!log.contains("HTTP status listening") && !log.contains("UDP discovery listening"));
    assert!(log.contains("[           resources] \x1b[0mStarted resource probe"));
    assert!(log.contains("\x1b[32mPANEL|color\tacross arguments\x1b[0m\n"));
    assert!(!log.contains("On this PC") && !log.contains("connect 127.0.0.1:"));
    assert!(log.contains("\x1b[36m   _____  \x1b[94m __   __"));
    assert!(
        !log.lines()
            .any(|line| line.contains("[       fxserver-rust] ") && line.contains("FxServer-Rust"))
    );
    intercom_request(
        &http,
        "/intercom/monitor",
        r#"{"$statsVersion":1,"jwe":"demo","unexpected":"hidden"}"#,
    )?;
    writeln!(input, "txaReportResources")?;
    let report = intercom_request(&http, "/intercom/resources", "{}")?;
    let list = report["resources"]
        .as_array()
        .context("missing resources")?;
    assert_eq!(list.len(), 3);
    assert!(
        list.iter()
            .any(|entry| entry["name"] == "probe" && entry["status"] == "started")
    );
    for (name, path) in [
        ("monitor", "system_resources"),
        ("probe", "root"),
        ("nested_probe", "[addons]/[ox]"),
    ] {
        let entry = list
            .iter()
            .find(|entry| entry["name"] == name)
            .with_context(|| format!("missing {name} in the resource report"))?;
        assert_eq!(entry["path"], path);
    }
    let announcement = r#"txaEvent "announcement" "{\"message\":\"left; right\"}""#;
    writeln!(input, "{announcement}")?;
    let log = wait_for_log(&mut server, &log_file, |log| {
        log.contains("PANEL|message|left; right")
    })?;
    assert!(
        !log.contains("forbidden") && !log.contains("test-only-private"),
        "{log}"
    );
    let mut connection = TcpStream::connect_timeout(&server_address, Duration::from_secs(2))?;
    connection.set_read_timeout(Some(Duration::from_secs(2)))?;
    connection.write_all(
        b"GET /monitor/stats.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )?;
    let mut response = String::new();
    connection.read_to_string(&mut response)?;
    ensure!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        response.contains("demo") && !response.contains("unexpected"),
        "{response}"
    );
    let admission = |id| {
        let body =
            format!("method=initConnect&name=MonitorTest&guid={id}&protocol=12&gameName=gta5");
        client_request(server_address, &body)
    };
    let countdown =
        r#"txaEvent "scheduledRestart" "{\"secondsRemaining\":60,\"translatedMessage\":\"soon\"}""#;
    writeln!(input, "{countdown}")?;
    wait_for_log(&mut server, &log_file, |log| {
        log.contains("PANEL|countdown|60")
    })?;
    assert!(admission(1101)?.contains("\"token\""));
    let shutdown = r#"txaEvent "serverShuttingDown" "{\"message\":\"maintenance\"}""#;
    writeln!(input, "{shutdown}")?;
    wait_for_log(&mut server, &log_file, |log| {
        log.contains("PANEL|shutdown|maintenance")
    })?;
    let rejected = admission(1102)?;
    assert!(rejected.contains("Server is shutting down"));
    assert!(!rejected.contains("\"token\""));
    writeln!(input, "quit")?;
    Ok(())
}

#[test]
fn watchdog_ignores_waiting_coroutines_and_terminates_a_stalled_callback() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    resource(
        &root.join("resources"),
        "watchdog_probe",
        r#"
CreateThread(function()
    Wait(900)
    print("WATCHDOG_PROBE ready")
end)

AddEventHandler("watchdog:stall", function()
    print("WATCHDOG_PROBE inside callback")
    for index = 1, 1000 do
        GetPasswordHash("watchdog test input")
    end
    error("watchdog did not interrupt the callback")
end)

RegisterCommand("stallprobe", function()
    TriggerEvent("watchdog:stall")
end, false)
"#,
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['watchdog_probe']\n\
         [watchdog]\nwarn_after_ms = 500\nshutdown_after_ms = 1500\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    let ready = wait_for_log(&mut server, &path, |log| {
        log.contains("WATCHDOG_PROBE ready")
    })?;
    assert!(!ready.contains("Watchdog "), "{ready}");
    writeln!(input, "stallprobe")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = server.0.try_wait()? {
            break status;
        }
        ensure!(
            Instant::now() < deadline,
            "watchdog did not terminate the child"
        );
        thread::sleep(Duration::from_millis(10));
    };
    let log = fs::read_to_string(path)?;
    assert_eq!(status.code(), Some(70), "{log}");
    let reports: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("Watchdog "))
        .collect();
    assert_eq!(reports.len(), 2, "{log}");
    assert!(
        reports[0].starts_with("Watchdog warning: svMain stalled"),
        "{log}"
    );
    assert!(
        reports[1].starts_with("Watchdog terminating process: svMain stalled"),
        "{log}"
    );
    for report in reports {
        assert!(
            report.ends_with("(resource \"watchdog_probe\", callback \"event:watchdog:stall\")"),
            "{log}"
        );
    }
    Ok(())
}

#[test]
fn matches_stock_native_object_result_markers() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    resource(
        &root.join("resources"),
        "object_results",
        include_str!("fixtures/native-object-results/probe.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['object_results']\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    let log = wait_for_log(&mut server, &path, |log| log.contains("OBJECT-PROBE|done"))?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("OBJECT-PROBE|"))
        .collect();
    let mut actual: Vec<_> = actual.into_iter().map(str::to_owned).collect();
    for (label, reason) in [
        ("integer-as-object", "result type is not an object"),
        ("integer-as-vector", "result type is not a vector"),
        ("object-as-string", "result type is not a string"),
    ] {
        writeln!(input, "object_result_mismatch {label}")?;
        wait_for_log(&mut server, &path, |log| log.contains(reason))?;
        actual.push(format!("OBJECT-PROBE|{label}|false|{reason}"));
    }
    let stock: Vec<_> = include_str!("fixtures/native-object-results/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, stock);
    Ok(())
}

#[test]
fn matches_stock_coordinate_result_shapes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    resource(
        &root.join("resources"),
        "coords_probe",
        include_str!("fixtures/onesync-entity-coordinates/probe.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['coords_probe']\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    let log = wait_for_log(&mut server, &path, |log| log.contains("COORDS-PROBE|done"))?;
    assert!(log.contains("COORDS-DETAIL|zero|0|0|0|0|0|0"));
    let mut actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("COORDS-PROBE|"))
        .map(str::to_owned)
        .collect();
    let reason = "result type is not a string";
    writeln!(input, "coords_probe_error string-marker")?;
    wait_for_log(&mut server, &path, |log| log.contains(reason))?;
    actual.push(format!("COORDS-PROBE|string-marker|{reason}"));
    let stock: Vec<_> = include_str!("fixtures/onesync-entity-coordinates/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, stock);
    writeln!(input, "coords_probe_error missing")?;
    wait_for_log(&mut server, &path, |log| {
        log.contains("COORDS-DETAIL|missing|0|0|0|0|0|0")
    })?;
    Ok(())
}

#[test]
fn matches_stock_entity_property_defaults() -> Result<()> {
    check_startup_records(
        "entity_properties",
        "ENTITY-PROPERTIES|",
        include_str!("fixtures/onesync-entity-properties/probe.lua"),
        include_str!("fixtures/onesync-entity-properties/expected.log"),
    )
}

#[test]
fn matches_stock_motion_result_shapes() -> Result<()> {
    check_startup_records(
        "entity_motion",
        "ENTITY-MOTION|",
        include_str!("fixtures/onesync-entity-motion/probe.lua"),
        include_str!("fixtures/onesync-entity-motion/expected.log"),
    )
}

#[test]
fn matches_stock_orientation_result_shapes() -> Result<()> {
    check_startup_records(
        "entity_orientation",
        "ENTITY-ORIENTATION|",
        include_str!("fixtures/onesync-entity-orientation/probe.lua"),
        include_str!("fixtures/onesync-entity-orientation/expected.log"),
    )
}

#[test]
fn matches_stock_health_result_defaults() -> Result<()> {
    check_startup_records(
        "entity_health",
        "HEALTH-PROBE|",
        include_str!("fixtures/onesync-entity-health/probe.lua"),
        include_str!("fixtures/onesync-entity-health/expected.log"),
    )
}

#[test]
fn matches_stock_entity_flag_defaults() -> Result<()> {
    check_startup_records(
        "entity_flags",
        "FLAGS-PROBE|",
        include_str!("fixtures/onesync-entity-flags/probe.lua"),
        include_str!("fixtures/onesync-entity-flags/expected.log"),
    )
}

#[test]
fn matches_stock_vehicle_seat_defaults() -> Result<()> {
    check_startup_records(
        "vehicle_seats",
        "SEAT-PROBE|",
        include_str!("fixtures/onesync-vehicle-seats/probe.lua"),
        include_str!("fixtures/onesync-vehicle-seats/expected.log"),
    )
}

#[test]
fn matches_stock_vehicle_door_defaults() -> Result<()> {
    check_startup_records(
        "vehicle_doors",
        "DOORS-PROBE|",
        include_str!("fixtures/onesync-vehicle-doors/probe.lua"),
        include_str!("fixtures/onesync-vehicle-doors/expected.log"),
    )
}

#[test]
fn matches_stock_vehicle_appearance_defaults() -> Result<()> {
    check_startup_records(
        "vehicle_appearance",
        "APPEARANCE-PROBE|",
        include_str!("fixtures/onesync-vehicle-appearance/probe.lua"),
        include_str!("fixtures/onesync-vehicle-appearance/expected.log"),
    )
}

#[test]
fn matches_stock_vehicle_detail_defaults() -> Result<()> {
    check_startup_records(
        "vehicle_detail",
        "DETAIL-PROBE|",
        include_str!("fixtures/onesync-vehicle-detail/probe.lua"),
        include_str!("fixtures/onesync-vehicle-detail/expected.log"),
    )
}

#[test]
fn matches_stock_vehicle_light_defaults() -> Result<()> {
    check_startup_records(
        "vehicle_lights",
        "LIGHT-PROBE|",
        include_str!("fixtures/onesync-vehicle-lights/probe.lua"),
        include_str!("fixtures/onesync-vehicle-lights/expected.log"),
    )
}

#[test]
fn matches_stock_helicopter_health_defaults() -> Result<()> {
    check_startup_records(
        "heli_health",
        "HELI-HEALTH|zero|",
        include_str!("fixtures/onesync-heli-health/probe.lua"),
        include_str!("fixtures/onesync-heli-health/zero.log"),
    )
}

#[test]
fn matches_stock_aircraft_control_defaults() -> Result<()> {
    check_startup_records(
        "aircraft_controls",
        "AIRCRAFT-CONTROL|zero|",
        include_str!("fixtures/onesync-aircraft-controls/probe.lua"),
        include_str!("fixtures/onesync-aircraft-controls/zero.log"),
    )
}

#[test]
fn matches_stock_command_ownership_and_teardown() -> Result<()> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/command_ownership");
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    copy_fixture(&source, root)?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    wait_for_log(&mut server, &path, |log| {
        log.contains("HTTP status listening")
    })?;
    input.write_all(&fs::read(root.join("commands.txt"))?)?;
    input.flush()?;
    let log = wait_for_log(&mut server, &path, |log| {
        log.contains("command-owner end ") && log.ends_with('\n')
    })?;
    let records = log
        .lines()
        .filter_map(|line| {
            line.find("command-owner ")
                .map(|start| line[start..].trim())
        })
        .collect::<Vec<_>>();
    let stock = fs::read_to_string(source.join("stock.log"))?;
    assert_eq!(records, stock.lines().collect::<Vec<_>>());
    Ok(())
}

fn check_startup_records(name: &str, prefix: &str, script: &str, expected: &str) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    resource(&root.join("resources"), name, script)?;
    fs::write(
        root.join("server.toml"),
        format!("bind = '127.0.0.1:0'\nstart_resources = ['{name}']\n"),
    )?;
    let (mut server, _input) = launch(root)?;
    let done = format!("{prefix}done");
    let log = wait_for_log(&mut server, &root.join("server.log"), |log| {
        log.contains(&done)
    })?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with(prefix))
        .collect();
    let stock: Vec<_> = expected.lines().collect();
    assert_eq!(actual, stock);
    Ok(())
}

#[test]
fn matches_stock_deferred_resource_tick() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    resource(
        &resources,
        "tick_target",
        include_str!("fixtures/resource-tick/tick_target/probe.lua"),
    )?;
    resource(
        &resources,
        "tick_caller",
        include_str!("fixtures/resource-tick/tick_caller/probe.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['tick_target', 'tick_caller']\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let log = wait_for_log(&mut server, &root.join("server.log"), |log| {
        log.contains("SCHED-TICK|done")
    })?;
    writeln!(input, "quit")?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("SCHED-TICK|"))
        .collect();
    let stock: Vec<_> = include_str!("fixtures/resource-tick/stock.log")
        .lines()
        .filter(|line| !line.starts_with("SCHED-TICK|nil."))
        .collect();
    assert_eq!(actual, stock);
    Ok(())
}

#[test]
fn matches_stock_state_bag_callbacks_across_resource_stop_and_start() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    resource(
        &resources,
        "bag_listener",
        include_str!("fixtures/state-bag-handlers/bag_listener.lua"),
    )?;
    resource(
        &resources,
        "bag_writer",
        include_str!("fixtures/state-bag-handlers/bag_writer.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['bag_listener', 'bag_writer']\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    wait_for_log(&mut server, &path, |log| {
        log.contains("HTTP status listening")
    })?;
    for (command, marker) in [
        ("bag_write_probe seed", "BAG-PROBE|after|seed|"),
        ("bag_write_probe repeat", "BAG-PROBE|after|repeat|"),
        ("bag_write_probe local", "BAG-PROBE|after|local|"),
        ("bag_write_probe delete", "BAG-PROBE|after|delete|"),
        ("bag_remove_probe", "BAG-PROBE|removed"),
        ("bag_write_probe 11", "BAG-PROBE|after|11|"),
        (
            "stop bag_listener; bag_write_probe 12",
            "BAG-PROBE|after|12|",
        ),
    ] {
        writeln!(input, "{command}")?;
        wait_for_log(&mut server, &path, |log| log.contains(marker))?;
    }
    writeln!(input, "start bag_listener; bag_write_probe 13")?;
    let log = wait_for_log(&mut server, &path, |log| {
        log.contains("BAG-PROBE|after|13|")
    })?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("BAG-PROBE|"))
        .collect();
    let expected: Vec<_> = include_str!("fixtures/state-bag-handlers/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn preserves_resource_kvp_across_live_stop_and_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    resource(
        &resources,
        "kvp_owner",
        include_str!("fixtures/live-kvp-lifecycle/kvp_owner.lua"),
    )?;
    resource(
        &resources,
        "kvp_observer",
        include_str!("fixtures/live-kvp-lifecycle/kvp_observer.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['kvp_owner', 'kvp_observer']\n",
    )?;
    let (mut server, mut input) = launch(root)?;
    let path = root.join("server.log");
    wait_for_log(&mut server, &path, |log| {
        log.contains("HTTP status listening")
    })?;
    writeln!(input, "set kvp_fixture_round 7")?;
    for (command, phase, count) in [
        ("kvp_seed", "KVP-LIVE|event|", 1),
        ("kvp_observe", "KVP-LIVE|observer|", 1),
        ("stop kvp_owner", "KVP-LIVE|stop|", 1),
        (
            "set kvp_fixture_round 8; kvp_observe",
            "KVP-LIVE|observer|",
            2,
        ),
        ("start kvp_owner", "KVP-LIVE|start|", 2),
        ("restart kvp_owner", "KVP-LIVE|start|", 3),
    ] {
        writeln!(input, "{command}")?;
        wait_for_log(&mut server, &path, |log| {
            log.matches(phase).count() >= count
        })?;
    }
    writeln!(input, "kvp_snapshot seed")?;
    wait_for_log(&mut server, &path, |log| {
        log.contains("KVP-LIVE|snapshot|seed|")
    })?;
    resource(&resources, "kvp_new_resource", "")?;
    writeln!(input, "refresh; kvp_snapshot cached; kvp_snapshot refresh")?;
    let log = wait_for_log(&mut server, &path, |log| {
        log.contains("KVP-LIVE|snapshot|refresh|")
    })?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("KVP-LIVE|"))
        .collect();
    let expected: Vec<_> = include_str!("fixtures/live-kvp-lifecycle/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn distinguishes_missing_and_empty_resource_names() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['observer', 'demo']\n",
    )?;
    resource(&resources, "demo", "print('DEMO-BOOT')")?;
    resource(
        &resources,
        "observer",
        r#"
RegisterCommand('snapshot', function(_, args)
    print(('SNAP|%s|%s|%s'):format(
        args[1], GetResourceState('demo'), GetResourceState('')
    ))
end, false)
"#,
    )?;
    let path = root.join("server.log");
    let (mut server, mut input) = launch(root)?;
    let mut previous = wait_for_log(&mut server, &path, |log| {
        log.contains("HTTP status listening")
    })?;
    for verb in ["start", "stop", "ensure", "restart"] {
        let empty = match verb {
            "ensure" | "restart" => Some("Couldn't find resource ."),
            _ => None,
        };
        for (case, suffix, expected) in [
            (
                "missing",
                "",
                Some("Argument count mismatch (passed 0, wanted 1)"),
            ),
            ("empty", " \"\"", empty),
            ("space", " \" \"", Some("Couldn't find resource  .")),
        ] {
            let id = format!("{verb}-{case}");
            writeln!(input, "{verb}{suffix}; snapshot {id}")?;
            let marker = format!("SNAP|{id}|started|missing");
            let log = wait_for_log(&mut server, &path, |log| log.contains(&marker))?;
            let delta = &log[previous.len()..];
            let diagnostics = delta.lines().filter(|line| {
                line.contains("Argument count mismatch") || line.contains("Couldn't find resource")
            });
            assert!(diagnostics.eq(expected), "{id}: {delta}");
            assert!(!delta.contains("DEMO-BOOT"), "{id}: {delta}");
            previous = log;
        }
    }
    Ok(())
}

#[test]
fn refresh_reloads_list_metadata_and_script_order_after_a_same_length_edit() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let unit = root.join("resources/order");
    fs::create_dir_all(&unit)?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['order']\n",
    )?;
    fs::write(unit.join("a.lua"), "order = (order or '') .. 'a'")?;
    fs::write(unit.join("b.lua"), "order = (order or '') .. 'b'")?;
    fs::write(
        unit.join("check.lua"),
        r#"
assert(GetNumResourceMetadata('order', 'server_script') == 3)
local first = GetResourceMetadata('order', 'server_script', 0)
local second = GetResourceMetadata('order', 'server_script', 1)
print(('ORDER|%s|%s|%s'):format(order, first, second))
"#,
    )?;
    let manifest = unit.join("fxmanifest.lua");
    let source = "fx_version 'cerulean'\ngame 'gta5'\n-- scripts\nserver_scripts {'a.lua','b.lua','check.lua',}\n";
    fs::write(&manifest, source)?;
    let (mut server, mut input) = launch(root)?;
    let log_path = root.join("server.log");
    wait_for_log(&mut server, &log_path, |log| {
        log.contains("ORDER|ab|a.lua|b.lua") && log.contains("HTTP status listening on ")
    })?;
    fs::write(
        &manifest,
        source.replace("'a.lua','b.lua'", "'b.lua','a.lua'"),
    )?;
    writeln!(input, "stop order; refresh; start order")?;
    let output = wait_for_log(&mut server, &log_path, |log| {
        log.contains("ORDER|ba|b.lua|a.lua")
    })?;
    assert_eq!(output.matches("ORDER|").count(), 2);
    writeln!(input, "quit verification")?;
    assert!(server.0.wait()?.success());
    Ok(())
}

#[test]
fn refreshes_starts_stops_and_restarts_from_the_resource_console() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['observer', 'gone', 'moving']\n\
         resource_write_permissions = { observer = ['moving'] }\n",
    )?;
    resource(
        &resources,
        "observer",
        r#"
for _, name in ipairs({
    'onResourceStarting', 'onResourceStart', 'onServerResourceStart',
    'onResourceStop', 'onServerResourceStop'
}) do
    AddEventHandler(name, function(resource)
        print(('lifecycle|%s|%s|%s'):format(name, resource, GetResourceState(resource)))
        if name == 'onResourceStarting' and resource == 'blocked' then
            CancelEvent()
        end
    end)
end
AddEventHandler('onResourceListRefresh', function()
    print(('refresh|%s|%s|%s|%s'):format(
        GetResourceState('gone'), GetResourceState('moving'),
        GetResourceState('fresh'), GetResourceState('blocked')
    ))
end)
local previousFile
RegisterCommand('observe_mount', function(_, args)
    local phase = args[1]
    assert(LoadResourceFile('moving', 'data.txt') == phase)
    assert(GetResourcePath('moving_alias'):find('former', 1, true))
    assert(GetResourceMetadata('moving_alias', 'provide', 0) == 'moving_alias')
    if phase == 'before' then
        assert(not SaveResourceFile('gone', 'late.txt', phase, #phase))
        assert(not io.open('@gone/late.txt', 'wb'))
        assert(LoadResourceFile('moving_alias', 'data.txt') == phase)
        assert(SaveResourceFile('moving_alias', 'written.txt', phase, #phase) == 1)
    else
        assert(GetResourceState('moving_alias') == 'uninitialized')
        assert(LoadResourceFile('moving_alias', 'data.txt') == nil)
        assert(SaveResourceFile('moving_alias', 'written.txt', phase, #phase) == false)
        assert(SaveResourceFile('moving', 'written.txt', phase, #phase) == 1)
        assert(not io.open(GetResourcePath('moving_alias') .. '/data.txt'))
    end
    if previousFile then
        assert(not previousFile:write('stale'))
        assert(previousFile:close())
    end
    assert(not io.open('@moving_alias/data.txt'))
    local file = assert(io.open('@moving/data.txt', 'rb'))
    assert(file:read('a') == phase and file:close())
    previousFile = assert(io.open(GetResourcePath('moving') .. '/io.txt', 'wb'))
    assert(previousFile:write(phase) and previousFile:flush())
    assert(LoadResourceFile('moving', 'io.txt') == phase)
    print('mount|files|' .. phase)
end, false)
"#,
    )?;
    fs::write(
        resources.join("observer/fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nshared_script '@moving_alias/alias.lua'\nshared_script '@moving/shared.lua'\nserver_script 'probe.lua'\n",
    )?;
    let script = r#"
local current = GetCurrentResourceName()
print(('script|%s|%s'):format(current, GetResourceState(current)))
AddEventHandler('onResourceStop', function(name)
    if name == current then
        print(('self-stop|%s|%s'):format(name, GetResourceState(current)))
    end
end)
"#;
    for name in [
        "gone",
        "[former]/moving",
        "[cat]/a",
        "[cat]/[nested]/b",
        "blocked",
    ] {
        resource(&resources, name, script)?;
    }
    let former = resources.join("[former]/moving");
    fs::write(
        former.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nprovide 'moving_alias'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(former.join("alias.lua"), "print('mount|alias|before')")?;
    fs::write(former.join("shared.lua"), "print('mount|script|before')")?;
    fs::write(former.join("data.txt"), "before")?;

    let log_path = root.join("server.log");
    let (mut server, mut input) = launch(root)?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("lifecycle|onServerResourceStart|moving|started")
    })?;
    let address = listener(&log)?;
    assert!(list_resources(address)?.iter().any(|name| name == "moving"));
    assert!(log.contains("mount|script|before"), "{log}");
    assert!(log.contains("mount|alias|before"), "{log}");
    writeln!(input, "add_filesystem_permission observer write gone")?;
    writeln!(input, "observe_mount before")?;
    wait_for_log(&mut server, &log_path, |log| {
        log.contains("mount|files|before")
    })?;
    assert_eq!(fs::read_to_string(former.join("written.txt"))?, "before");

    writeln!(input, "start [cat]; start a; start blocked")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("lifecycle|onServerResourceStart|b|started")
    })?;
    assert_eq!(log.matches("script|a|starting").count(), 1);
    assert!(log.find("script|a|starting") < log.find("script|b|starting"));
    assert!(log.contains("lifecycle|onResourceStarting|blocked|starting"));
    assert!(!log.contains("script|blocked|"));
    assert!(log.contains("lifecycle|onResourceStart|a|starting"));
    let names = list_resources(address)?;
    assert!(names.iter().any(|name| name == "a"));
    assert!(!names.iter().any(|name| name == "blocked"));

    writeln!(input, "ensure a")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.matches("lifecycle|onServerResourceStart|a|started")
            .count()
            == 2
    })?;
    assert_eq!(log.matches("script|a|starting").count(), 2);
    assert_eq!(log.matches("self-stop|a|started").count(), 1);
    assert!(log.contains("lifecycle|onServerResourceStop|a|started"));

    writeln!(input, "restart b")?;
    wait_for_log(&mut server, &log_path, |log| {
        log.matches("lifecycle|onServerResourceStart|b|started")
            .count()
            == 2
    })?;
    writeln!(input, "stop [cat]")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("lifecycle|onServerResourceStop|b|stopped")
    })?;
    assert_eq!(log.matches("self-stop|b|started").count(), 2);
    assert!(log.contains("lifecycle|onServerResourceStop|a|stopped"));
    let names = list_resources(address)?;
    assert!(!names.iter().any(|name| name == "a" || name == "b"));

    fs::remove_dir_all(resources.join("gone"))?;
    fs::create_dir(resources.join("[new]"))?;
    let relocated = resources.join("[new]/moving");
    fs::rename(&former, &relocated)?;
    fs::write(relocated.join("shared.lua"), "print('mount|script|after')")?;
    fs::write(relocated.join("data.txt"), "after")?;
    resource(&resources, "fresh", script)?;
    writeln!(input, "refresh")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("lifecycle|onServerResourceStop|moving|stopped")
            && log.contains("Refreshed resources.")
    })?;
    assert!(log.contains("refresh|started|stopped|stopped|stopped"));
    assert!(log.contains("self-stop|moving|started"));
    assert!(list_resources(address)?.iter().any(|name| name == "gone"));
    fs::create_dir(&former)?;
    fs::write(former.join("data.txt"), "old root")?;
    writeln!(input, "observe_mount after")?;
    wait_for_log(&mut server, &log_path, |log| {
        log.contains("mount|files|after")
    })?;
    assert_eq!(fs::read_to_string(relocated.join("written.txt"))?, "after");
    assert!(!former.join("written.txt").exists());
    assert_eq!(fs::read_to_string(relocated.join("io.txt"))?, "after");
    assert!(!former.join("io.txt").exists());

    writeln!(input, "start [new]; start fresh")?;
    wait_for_log(&mut server, &log_path, |log| {
        log.contains("lifecycle|onServerResourceStart|fresh|started")
    })?;
    let names = list_resources(address)?;
    assert!(names.iter().any(|name| name == "moving"));
    assert!(names.iter().any(|name| name == "fresh"));
    writeln!(input, "restart observer")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("mount|script|after")
    })?;
    assert_eq!(log.matches("mount|alias|before").count(), 1);
    Ok(())
}

#[test]
fn resolves_dependencies_and_admission_from_real_startup_and_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['dependent', 'cycle_a', 'missing', 'server_too_low', 'onesync_required', 'bad_game', 'bad_version', 'alias_consumer', 'done']\n",
    )?;
    for (name, version, game, declarations) in [
        ("dependency", "cerulean", "gta5", ""),
        (
            "dependent",
            "cerulean",
            "gta5",
            "dependencies { 'dependency', '/server:38790', '/native:0x4039b485' }",
        ),
        ("cycle_a", "bodacious", "gta5", "dependency 'cycle_b'"),
        ("cycle_b", "adamant", "gta5", "dependency 'cycle_a'"),
        ("missing", "cerulean", "gta5", "dependency 'absent_entry'"),
        (
            "server_too_low",
            "cerulean",
            "gta5",
            "dependency '/server:38791'",
        ),
        (
            "onesync_required",
            "cerulean",
            "gta5",
            "dependency '/onesync'",
        ),
        ("bad_game", "cerulean", "rdr3", ""),
        ("bad_version", "unknown", "gta5", ""),
        ("provider_one", "cerulean", "gta5", "provide 'alias'"),
        ("provider_two", "cerulean", "gta5", "provide 'alias'"),
        ("alias_consumer", "cerulean", "gta5", "dependency 'alias'"),
        ("done", "cerulean", "common", ""),
    ] {
        let script = r#"
local current = GetCurrentResourceName()
print('begin|' .. current)
AddEventHandler('onResourceStop', function(name)
    if name == current then print('stop|' .. name) end
end)
"#;
        resource(&resources, name, script)?;
        fs::write(
            resources.join(name).join("fxmanifest.lua"),
            format!(
                "fx_version '{version}'\ngame '{game}'\n{declarations}\nserver_script 'probe.lua'\n"
            ),
        )?;
    }

    let log_path = root.join("server.log");
    let (mut server, mut input) = launch(root)?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("FxServer-Rust HTTP status listening on")
    })?;
    let begins: Vec<_> = log
        .lines()
        .filter_map(|line| line.strip_prefix("begin|"))
        .collect();
    assert_eq!(
        &begins[..4],
        ["dependency", "dependent", "cycle_b", "cycle_a"]
    );
    assert!(matches!(begins[4], "provider_one" | "provider_two"));
    assert_eq!(&begins[5..], ["alias_consumer", "done"]);
    for diagnostic in [
        "Could not find dependency absent_entry",
        "server needs to be 38791 or higher",
        "OneSync needs to be enabled",
        "does not support the current game (gta5)",
        "does not specify an `fx_version`",
    ] {
        assert!(
            log.contains(diagnostic),
            "missing diagnostic {diagnostic}:\n{log}"
        );
    }
    let address = listener(&log)?;

    writeln!(input, "restart dependency")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.lines()
            .filter(|line| *line == "begin|dependency")
            .count()
            == 2
    })?;
    let stops: Vec<_> = log
        .lines()
        .filter_map(|line| line.strip_prefix("stop|"))
        .collect();
    assert_eq!(stops, ["dependent", "dependency"]);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let names = list_resources(address)?;
        if !names.iter().any(|name| name == "dependent") {
            assert!(names.iter().any(|name| name == "dependency"));
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "dependent survived provider restart"
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn waits_for_build_callbacks_before_loading_generated_lua_and_removes_factory_on_stop() -> Result<()>
{
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['builder', 'dependent', 'failed_build']\nresource_write_permissions = { builder = ['generated'] }\n",
    )?;
    resource(
        &resources,
        "builder",
        r#"
local function factory(target)
    return function()
        return {
            shouldBuild = function(name)
                return name == target and
                    (name == 'failed_build' or LoadResourceFile(name, 'generated.lua') == nil)
            end,
            build = function(name, done)
                print('build-start|' .. name)
                if name == 'failed_build' then
                    done(false, 'fixture build failure')
                    return
                end
                Wait(0)
                assert(SaveResourceFile(name, 'generated.lua', "print('build-script|generated')", -1))
                print('build-done|' .. name)
                done(true, '')
            end
        }
    end
end
RegisterResourceBuildTaskFactory('named', factory('generated'))
Citizen.InvokeNative(0x285B43CA, 'hash', Citizen.GetFunctionReference(factory('failed_build')))
"#,
    )?;
    resource(&resources, "generated", "")?;
    fs::write(
        resources.join("generated/fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'generated.lua'\n",
    )?;
    resource(
        &resources,
        "dependent",
        "assert(GetResourceState('generated') == 'starting')\nprint('build-script|dependent')",
    )?;
    let manifest = resources.join("dependent/fxmanifest.lua");
    let mut contents = fs::read_to_string(&manifest)?;
    contents.push_str("dependency 'generated'\n");
    fs::write(manifest, contents)?;
    resource(
        &resources,
        "failed_build",
        "print('build-script|failed_build')",
    )?;

    let log_path = root.join("server.log");
    let (mut server, mut input) = launch(root)?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("build-script|dependent")
    })?;
    assert!(log.contains("fixture build failure"));
    assert!(!log.contains("build-script|failed_build"));
    let expected = [
        "build-done|generated",
        "build-script|generated",
        "build-script|dependent",
    ];
    let positions = expected.map(|record| log.find(record).unwrap());
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));

    writeln!(input, "stop builder; start failed_build")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("build-script|failed_build")
    })?;
    assert_eq!(log.matches("build-start|failed_build").count(), 1);
    Ok(())
}

#[test]
fn transfers_callable_and_vector_values_through_events_and_exports_across_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resources = root.join("resources");
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['caller', 'provider']\n",
    )?;
    resource(
        &resources,
        "caller",
        r#"
local previous
AddEventHandler('fixture:vector', function(value, callback)
    assert(type(value) == 'vector3')
    Wait(0)
    assert(value.z == 3)
    print('live-event|' .. callback(value))
end)
AddEventHandler('onServerResourceStart', function(name)
    if name ~= 'provider' then return end
    local stale = previous
    if stale then
        CreateThread(function()
            print('previous-ref|check')
            stale()
            print('previous-ref|called')
        end)
    end
    local value, callback = exports.provider:transform(vector3(1, 2, 3))
    assert(type(value) == 'vector3' and value.z == 6)
    previous = callback
    print('live-export|' .. callback(value))
end)
"#,
    )?;
    let provider = |generation: u8| {
        format!(
            r#"
local generation = {generation}
local function describe(value)
    return ('%d/%.0f'):format(generation, value.z)
end
exports('transform', function(value)
    Wait(0)
    return value * 2, describe
end)
CreateThread(function()
    TriggerEvent('fixture:vector', vector3(1, 2, 3), describe)
end)
"#
        )
    };
    resource(&resources, "provider", &provider(1))?;

    let log_path = root.join("server.log");
    let (mut server, mut input) = launch(root)?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("live-export|1/6") && log.contains("live-event|1/3")
    })?;
    assert!(log.find("live-export|1/6") < log.find("live-event|1/3"));
    fs::write(resources.join("provider/probe.lua"), provider(2))?;
    writeln!(input, "restart provider")?;
    let log = wait_for_log(&mut server, &log_path, |log| {
        log.contains("live-export|2/6")
            && log.contains("live-event|2/3")
            && log.contains("previous-ref|check")
    })?;
    assert!(!log.contains("previous-ref|called"));
    Ok(())
}
