use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(8);
const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/server-administration"
);

struct Server {
    child: Child,
    input: ChildStdin,
}

impl Server {
    fn launch(root: &Path, args: &[&str]) -> Result<Self> {
        let log = File::create(root.join("server.log"))?;
        let mut child = Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let input = child.stdin.take().context("missing console input")?;
        Ok(Self { child, input })
    }

    fn send(&mut self, command: &str) -> Result<()> {
        writeln!(self.input, "{command}")?;
        Ok(())
    }

    fn wait_for(&mut self, root: &Path, marker: &str) -> Result<String> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let log = fs::read_to_string(root.join("server.log"))?;
            if log.contains(marker) {
                return Ok(log);
            }
            ensure!(
                self.child.try_wait()?.is_none() && Instant::now() < deadline,
                "server did not print {marker:?}:\n{log}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn exit(&mut self) -> Result<std::process::ExitStatus> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            ensure!(Instant::now() < deadline, "server did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn addresses(log: &str, prefix: &str) -> Result<Vec<SocketAddr>> {
    log.lines()
        .filter_map(|line| line.strip_prefix(prefix))
        .map(|line| {
            Ok(line
                .split_whitespace()
                .next()
                .context("empty address")?
                .parse()?)
        })
        .collect()
}

fn info(address: SocketAddr, path: &str, content: &str) -> Result<Value> {
    let mut connection = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
    connection.set_read_timeout(Some(Duration::from_secs(3)))?;
    let method = if content.is_empty() { "GET" } else { "POST" };
    write!(
        connection,
        "{method} {path} HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{content}",
        content.len()
    )?;
    let mut response = Vec::new();
    connection.read_to_end(&mut response)?;
    let response = String::from_utf8(response)?;
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .context("missing HTTP body")?;
    ensure!(
        headers.split_whitespace().nth(1) == Some("200"),
        "{headers}"
    );
    Ok(serde_json::from_str(body.trim())?)
}

fn discover(address: SocketAddr, expected: &[SocketAddr]) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.send_to(b"\xff\xff\xff\xffgetinfo admin", address)?;
    let mut reply = [0; 2048];
    let mut replies = Vec::new();
    for _ in expected {
        let (length, from) = socket.recv_from(&mut reply)?;
        assert!(reply[..length].starts_with(b"\xff\xff\xff\xffinfoResponse\n"));
        assert!(
            reply[..length]
                .windows(16)
                .any(|window| window == b"\\challenge\\admin")
        );
        replies.push(from);
    }
    replies.sort_unstable();
    assert_eq!(replies, expected);
    Ok(())
}

#[test]
fn binds_each_endpoint_and_honors_quit_reason() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("server.cfg"),
        "endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\nexec more.cfg\n",
    )?;
    fs::write(
        root.join("more.cfg"),
        "endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\n",
    )?;
    let mut server = Server::launch(root, &["+exec", "server.cfg"])?;
    server.wait_for(root, "UDP discovery listening")?;
    let deadline = Instant::now() + TIMEOUT;
    let (tcp, mut udp) = loop {
        let log = fs::read_to_string(root.join("server.log"))?;
        let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?;
        let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?;
        if tcp.len() == 2 && udp.len() == 2 {
            break (tcp, udp);
        }
        ensure!(Instant::now() < deadline, "missing endpoints: {log}");
        thread::sleep(Duration::from_millis(10));
    };
    assert_ne!(tcp[0], tcp[1]);
    assert_ne!(udp[0], udp[1]);
    for address in tcp {
        assert!(info(address, "/info.json", "")?["resources"].is_array());
    }
    udp.sort_unstable();
    for &address in &udp {
        discover(address, &udp)?;
    }
    server.send("quit \"fixture shutdown\"")?;
    assert!(server.exit()?.success());
    assert!(fs::read_to_string(root.join("server.log"))?.contains("-> Quitting: fixture shutdown"));
    Ok(())
}

#[test]
fn reports_bind_errors_and_keeps_other_tcp_listeners_available() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    for (protocol, address) in [("tcp", tcp.local_addr()?), ("udp", udp.local_addr()?)] {
        fs::write(
            root.join("server.cfg"),
            format!("endpoint_add_{protocol} 127.0.0.1:0\nendpoint_add_{protocol} {address}\n"),
        )?;
        let mut server = Server::launch(root, &["+exec", "server.cfg"])?;
        let error = format!(
            "could not bind {} endpoint {address}",
            protocol.to_uppercase()
        );
        if protocol == "tcp" {
            let log = server.wait_for(root, "HTTP status listening")?;
            assert!(log.contains(&error), "{log}");
            let listeners = addresses(&log, "FxServer-Rust HTTP status listening on http://")?;
            assert_eq!(listeners.len(), 1);
            assert!(info(listeners[0], "/info.json", "")?["resources"].is_array());
            server.send("quit")?;
            assert!(server.exit()?.success());
        } else {
            assert!(!server.exit()?.success());
            let log = fs::read_to_string(root.join("server.log"))?;
            assert!(log.contains(&error), "{log}");
            assert!(!log.contains("listening on"), "{log}");
        }
    }
    Ok(())
}

#[test]
fn applies_live_command_grants_and_cleans_up_resource_commands() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config = format!(
        "bind = '127.0.0.1:0'\nresources_dir = '{FIXTURES}'\nstart_resources = ['admin_owner', 'admin_worker']\n"
    );
    fs::write(root.join("server.toml"), config)?;
    let mut server = Server::launch(root, &["server.toml"])?;
    server.wait_for(root, "HTTP status listening")?;
    server.send("admin_owned \"two words\" tail")?;
    server.wait_for(root, "ADMIN|owned|integer:0|integer:2|string:two words|string:tail|string:admin_owned \"two words\" tail")?;
    server.send("add_ace group.admin_console command.admin_owned deny; add_principal system.console group.admin_console; admin_owned console-denied; remove_principal system.console group.admin_console; admin_owned console-restored")?;
    let log = server.wait_for(root, "string:console-restored")?;
    assert!(!log.contains("string:console-denied"));
    server.send("admin_worker_call before")?;
    server.wait_for(root, "ADMIN|worker-done|before")?;
    server.send("add_principal resource.admin_worker group.admin_fixture; add_ace group.admin_fixture command.admin_owned allow; admin_worker_call granted")?;
    server.wait_for(root, "ADMIN|worker-done|granted")?;
    server
        .send("add_ace resource.admin_worker command.admin_owned deny; admin_worker_call denied")?;
    server.wait_for(root, "ADMIN|worker-done|denied")?;
    server.send(
        "remove_ace resource.admin_worker command.admin_owned deny; admin_worker_call restored",
    )?;
    server.wait_for(root, "ADMIN|worker-done|restored")?;
    server.send(
        "remove_principal resource.admin_worker group.admin_fixture; admin_worker_call removed",
    )?;
    server.wait_for(root, "ADMIN|worker-done|removed")?;
    server.send("admin_report ready; stop admin_owner; admin_worker_list")?;
    let log = server.wait_for(root, "ADMIN|released|0")?;
    assert!(log.contains("ADMIN|snapshot|string:ready|integer:1|boolean:false|boolean:false|boolean:false|string:admin_owner|integer:-1|string:admin_open,admin_owned,admin_report"), "{log}");
    assert!(log.contains("ADMIN|owner-stop|string:admin_owner"));
    for label in ["granted", "restored"] {
        assert!(
            log.contains(&format!(
                "string:resource-{label}|nil:nil|string:admin_owned resource-{label}"
            )),
            "{log}"
        );
    }
    for label in ["before", "denied", "removed"] {
        assert!(!log.contains(&format!("string:resource-{label}")), "{log}");
    }
    assert_eq!(
        log.matches("Access denied for command admin_owned.")
            .count(),
        4
    );
    server.send("quit admin-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

fn rage_hash(text: &str) -> u32 {
    let mut hash = 0u32;
    for byte in text.bytes() {
        hash = hash.wrapping_add(u32::from(byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

struct PlayerPeer {
    host: Host<UdpSocket>,
    peer: PeerID,
    id: u16,
}

impl PlayerPeer {
    fn connect(tcp: SocketAddr, udp: SocketAddr, guid: u64) -> Result<Self> {
        let content = format!(
            "method=initConnect&name=Administration+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let session = info(tcp, "/client", &content)?;
        let token = session["token"]
            .as_str()
            .with_context(|| format!("missing local session token: {}", session["error"]))?;
        let mut host = Host::new(
            UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?,
            HostSettings {
                peer_limit: 1,
                channel_limit: 2,
                ..HostSettings::default()
            },
        )
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let peer = host
            .connect(udp, 2, rage_hash(&token.to_ascii_lowercase()))
            .map_err(|error| anyhow::anyhow!("{error:?}"))?
            .id();
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match host.service()?.map(rusty_enet::Event::no_ref) {
                Some(EventNoRef::Connect { .. }) => {
                    let mut packet = 1u32.to_le_bytes().to_vec();
                    packet.extend_from_slice(format!("token={token}&guid={guid}").as_bytes());
                    host.peer_mut(peer).send(0, &Packet::reliable(packet))?;
                }
                Some(EventNoRef::Receive { packet, .. })
                    if packet.data().starts_with(&1u32.to_le_bytes()) =>
                {
                    let id = std::str::from_utf8(&packet.data()[4..])?
                        .split_whitespace()
                        .next()
                        .context("missing network id")?
                        .parse()?;
                    return Ok(Self { host, peer, id });
                }
                _ => {}
            }
            ensure!(Instant::now() < deadline, "player did not connect");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn send(&mut self, command: &str) -> Result<()> {
        let mut packet = rage_hash("msgServerCommand").to_le_bytes().to_vec();
        packet.extend_from_slice(&u16::try_from(command.len())?.to_le_bytes());
        packet.extend_from_slice(command.as_bytes());
        packet.extend_from_slice(&0u32.to_le_bytes());
        self.host
            .peer_mut(self.peer)
            .send(0, &Packet::reliable(packet))?;
        self.host.flush();
        Ok(())
    }

    fn command_print(&mut self) -> Result<Option<String>> {
        let Some(EventNoRef::Receive { packet, .. }) =
            self.host.service()?.map(rusty_enet::Event::no_ref)
        else {
            return Ok(None);
        };
        let bytes = packet.data();
        let event = b"__cfx_internal:serverPrint\0";
        if bytes.starts_with(&rage_hash("msgNetEvent").to_le_bytes())
            && bytes.get(8..8 + event.len()) == Some(event)
        {
            let (output,): (String,) = rmp_serde::from_slice(&bytes[8 + event.len()..])?;
            return Ok(Some(output));
        }
        Ok(None)
    }

    fn wait_command_print(&mut self) -> Result<String> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(output) = self.command_print()? {
                return Ok(output);
            }
            ensure!(
                Instant::now() < deadline,
                "player command produced no output"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_shutdown(&mut self, reason: &str) -> Result<()> {
        let expected = [
            b"\xff\xff\xff\xfferror Server shutting down: ",
            reason.as_bytes(),
        ]
        .concat();
        let deadline = Instant::now() + TIMEOUT;
        let mut bytes = [0; 2048];
        loop {
            match self.host.socket().peek_from(&mut bytes) {
                Ok((length, _)) if bytes[..length] == expected => return Ok(()),
                Ok(_) => {
                    self.host.service()?;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
            ensure!(
                Instant::now() < deadline,
                "player did not receive shutdown reason"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn gates_commands_from_an_admitted_peer_on_the_secondary_udp_endpoint() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config = format!(
        "local_game = true\ntcp_endpoints = ['127.0.0.1:0']\nudp_endpoints = ['127.0.0.1:0', '127.0.0.1:0']\nresources_dir = '{FIXTURES}'\nstart_resources = ['admin_owner']\n"
    );
    fs::write(root.join("server.toml"), config)?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let deadline = Instant::now() + TIMEOUT;
    let udp = loop {
        let log = fs::read_to_string(root.join("server.log"))?;
        if let [_, second] =
            addresses(&log, "FxServer-Rust UDP discovery listening on ")?.as_slice()
        {
            break *second;
        }
        ensure!(
            Instant::now() < deadline,
            "secondary UDP endpoint was not reported"
        );
        thread::sleep(Duration::from_millis(10));
    };
    let mut player = PlayerPeer::connect(tcp, udp, 42)?;
    assert_eq!(player.id, 1);
    player.send("admin_open player-open")?;
    assert!(
        player
            .wait_command_print()?
            .contains("ADMIN|open|integer:1|integer:1|string:player-open")
    );
    player.send("admin_owned before")?;
    assert_eq!(
        player.wait_command_print()?,
        "Access denied for command admin_owned.\n"
    );

    server.send("add_principal player.1 group.admin_fixture; add_ace group.admin_fixture command.admin_owned allow; admin_report grant")?;
    let log = server.wait_for(
        root,
        "ADMIN|snapshot|string:grant|integer:1|boolean:false|integer:1|integer:1",
    )?;
    assert!(!log.contains("string:before"));
    player.send("admin_owned \"player argument\"")?;
    assert_eq!(
        player.wait_command_print()?,
        "ADMIN|owned|integer:1|integer:1|string:player argument|nil:nil|string:admin_owned \"player argument\"\n"
    );

    server
        .send("remove_ace group.admin_fixture command.admin_owned allow; admin_report revoked")?;
    server.wait_for(
        root,
        "ADMIN|snapshot|string:revoked|integer:1|boolean:false|boolean:false|boolean:false",
    )?;
    player.send("admin_owned after")?;
    player.send("admin_open finished")?;
    assert_eq!(
        player.wait_command_print()?,
        "Access denied for command admin_owned.\n"
    );
    assert!(
        player
            .wait_command_print()?
            .contains("ADMIN|open|integer:1|integer:1|string:finished")
    );
    let log = fs::read_to_string(root.join("server.log"))?;
    assert!(!log.contains("Access denied for command admin_owned."));
    assert!(!log.contains("string:finished"));
    assert!(!log.contains("string:after"));
    server.send("quit player-fixture")?;
    player.wait_shutdown("player-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires an isolated FXServer fixture and its paired comparison driver"]
fn drives_admin_comparison_peer() -> Result<()> {
    let tcp: SocketAddr = std::env::var("FX_ADMIN_TCP")?.parse()?;
    let udp: SocketAddr = std::env::var("FX_ADMIN_UDP")?.parse()?;
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let directory = std::path::PathBuf::from(
        std::env::var_os("FX_ADMIN_STEPS").context("missing comparison directory")?,
    );
    let mut player = PlayerPeer::connect(tcp, udp, 424242)?;
    fs::write(directory.join("player-id"), player.id.to_string())?;
    let mut output = fs::File::create(directory.join("client-output"))?;
    for (phase, commands) in [
        (
            "initial",
            &["admin_open player-open", "admin_owned player-before"][..],
        ),
        ("granted", &["admin_owned \"player argument\""][..]),
        (
            "revoked",
            &["admin_owned player-after", "admin_open player-done"][..],
        ),
    ] {
        let deadline = Instant::now() + TIMEOUT;
        while !directory.join(phase).is_file() {
            if let Some(text) = player.command_print()? {
                output.write_all(text.as_bytes())?;
            }
            ensure!(
                Instant::now() < deadline,
                "comparison phase {phase} timed out"
            );
            thread::sleep(Duration::from_millis(5));
        }
        for command in commands {
            player.send(command)?;
        }
        fs::write(directory.join(format!("{phase}-sent")), "")?;
    }
    let deadline = Instant::now() + TIMEOUT;
    while !directory.join("done").is_file() {
        if let Some(text) = player.command_print()? {
            output.write_all(text.as_bytes())?;
        }
        ensure!(Instant::now() < deadline, "comparison did not finish");
        thread::sleep(Duration::from_millis(5));
    }
    player.wait_shutdown("fixture shutdown")?;
    fs::write(directory.join("shutdown-reason"), "fixture shutdown")?;
    Ok(())
}
