use std::{
    collections::BTreeMap,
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
        Self::launch_with_env(root, args, &[])
    }

    fn launch_with_env(root: &Path, args: &[&str], vars: &[(&str, &str)]) -> Result<Self> {
        Self::launch_binary(
            Path::new(env!("CARGO_BIN_EXE_fxserver-rust")),
            root,
            args,
            vars,
        )
    }

    fn launch_binary(
        binary: &Path,
        root: &Path,
        args: &[&str],
        vars: &[(&str, &str)],
    ) -> Result<Self> {
        let log = File::create(root.join("server.log"))?;
        let mut child = Command::new(binary)
            .args(args)
            .envs(vars.iter().copied())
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
        self.wait_for_count(root, marker, 1)
    }

    fn wait_for_count(&mut self, root: &Path, marker: &str, count: usize) -> Result<String> {
        self.wait_for_count_with_timeout(root, marker, count, TIMEOUT)
    }

    fn wait_for_count_with_timeout(
        &mut self,
        root: &Path,
        marker: &str,
        count: usize,
        timeout: Duration,
    ) -> Result<String> {
        let deadline = Instant::now() + timeout;
        loop {
            let log = fs::read_to_string(root.join("server.log"))?;
            if log.matches(marker).take(count).count() == count {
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
    http_json(address, path, content, "")
}

fn http_json(address: SocketAddr, path: &str, content: &str, extra_headers: &str) -> Result<Value> {
    let mut connection = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
    connection.set_read_timeout(Some(Duration::from_secs(3)))?;
    let method = if content.is_empty() { "GET" } else { "POST" };
    write!(
        connection,
        "{method} {path} HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\n{extra_headers}Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{content}",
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

struct PlayerPeer<S: rusty_enet::Socket = UdpSocket> {
    host: Host<S>,
    peer: PeerID,
    id: u16,
}

impl PlayerPeer {
    fn connect(tcp: SocketAddr, udp: SocketAddr, guid: u64) -> Result<Self> {
        Self::connect_with_ticket(tcp, udp, guid, None)
    }

    fn connect_with_ticket(
        tcp: SocketAddr,
        udp: SocketAddr,
        guid: u64,
        ticket: Option<&str>,
    ) -> Result<Self> {
        Self::connect_session(tcp, udp, guid, ticket).map(|(peer, _)| peer)
    }
}

impl<S> PlayerPeer<S>
where
    S: rusty_enet::Socket<Address = SocketAddr, Error = std::io::Error> + From<UdpSocket>,
{
    fn connect_session(
        tcp: SocketAddr,
        udp: SocketAddr,
        guid: u64,
        ticket: Option<&str>,
    ) -> Result<(Self, String)> {
        let content = format!(
            "method=initConnect&name=Administration+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let content = match ticket {
            Some(ticket) => form_urlencoded::Serializer::new(content)
                .append_pair("cfxTicket2", ticket)
                .finish(),
            None => content,
        };
        let deadline = Instant::now() + TIMEOUT;
        let session = loop {
            let session = info(tcp, "/client", &content)?;
            if session["error"] != "The server is starting up." || Instant::now() >= deadline {
                break session;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let token = session["token"]
            .as_str()
            .with_context(|| format!("missing local session token: {}", session["error"]))?;
        let mut host = Host::new(
            S::from(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?),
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
                    return Ok((Self { host, peer, id }, token.to_owned()));
                }
                _ => {}
            }
            ensure!(Instant::now() < deadline, "player did not connect");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn send_event(&mut self, name: &str, args: impl serde::Serialize) -> Result<()> {
        self.send_event_bytes(name, &rmp_serde::to_vec(&args)?)
    }

    fn send_event_bytes(&mut self, name: &str, payload: &[u8]) -> Result<()> {
        let mut packet = rage_hash("msgServerEvent").to_le_bytes().to_vec();
        packet.extend_from_slice(&u16::try_from(name.len() + 1)?.to_le_bytes());
        packet.extend_from_slice(name.as_bytes());
        packet.push(0);
        packet.extend_from_slice(payload);
        self.host
            .peer_mut(self.peer)
            .send(0, &Packet::reliable(packet))?;
        self.host.flush();
        Ok(())
    }
}

impl PlayerPeer {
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

    fn claim_legacy_host(&mut self) -> Result<()> {
        let mut packet = rage_hash("msgIHost").to_le_bytes().to_vec();
        packet.extend_from_slice(&1234u32.to_le_bytes());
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

    fn wait_convars(&mut self, name: &str, value: &str) -> Result<BTreeMap<String, String>> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(EventNoRef::Receive { packet, .. }) =
                self.host.service()?.map(rusty_enet::Event::no_ref)
                && let Some(data) = packet
                    .data()
                    .strip_prefix(&rage_hash("msgConVars").to_le_bytes())
            {
                let values: BTreeMap<String, String> = rmp_serde::from_slice(data)?;
                if values.get(name).is_some_and(|actual| actual == value) {
                    return Ok(values);
                }
            }
            ensure!(
                Instant::now() < deadline,
                "missing replicated convar {name}={value}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn poll_player_event<R: serde::de::DeserializeOwned>(
        &mut self,
        event: &[u8],
    ) -> Result<Option<R>> {
        while let Some(packet) = self.host.service()?.map(rusty_enet::Event::no_ref) {
            match packet {
                EventNoRef::Receive { packet, .. }
                    if packet
                        .data()
                        .starts_with(&rage_hash("msgNetEvent").to_le_bytes())
                        && packet.data().get(8..8 + event.len()) == Some(event) =>
                {
                    return Ok(Some(rmp_serde::from_slice(
                        &packet.data()[8 + event.len()..],
                    )?));
                }
                EventNoRef::Disconnect { .. } => anyhow::bail!("player {} disconnected", self.id),
                _ => {}
            }
        }
        Ok(None)
    }

    fn wait_player_event<R: serde::de::DeserializeOwned>(
        &mut self,
        event: &[u8],
        matching: impl Fn(&R) -> bool,
    ) -> Result<R> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(value) = self.poll_player_event(event)?
                && matching(&value)
            {
                return Ok(value);
            }
            ensure!(Instant::now() < deadline, "missing player event: {event:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_shutdown(&mut self, reason: &str) -> Result<()> {
        self.wait_error(&format!("Server shutting down: {reason}"))
    }

    fn wait_error(&mut self, reason: &str) -> Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        let mut bytes = [0; 2048];
        loop {
            match self.host.socket().recv_from(&mut bytes) {
                Ok((length, _)) => {
                    if let Some(message) = bytes[..length].strip_prefix(b"\xff\xff\xff\xfferror ") {
                        assert_eq!(message, reason.as_bytes(), "unexpected error packet");
                        return Ok(());
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
            ensure!(
                Instant::now() < deadline,
                "player did not receive error {reason:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn wait_player_status(address: SocketAddr, matching: impl Fn(&[Value]) -> bool) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let status = http_json(
            address,
            "/players.json",
            "",
            "X-Players-Token: player-admin-fixture\r\n",
        )?;
        if matching(status.as_array().context("missing player list")?) {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "unexpected player list: {status}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn drive_player_administration(tcp: SocketAddr, udp: SocketAddr) -> Result<()> {
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let first_guid = 500_000 + u64::from(std::process::id()) * 2;
    let mut observer = PlayerPeer::connect(tcp, udp, first_guid)?;
    observer.claim_legacy_host()?;
    let mut player = PlayerPeer::connect(tcp, udp, first_guid + 1)?;
    let id = player.id;
    wait_player_status(tcp, |players| {
        players
            .iter()
            .any(|entry| entry["id"] == id && entry["name"] == "Pending Probe")
    })?;

    observer.send(&format!("player_admin_rename {id}"))?;
    let renamed: (u16, String, String, String) = observer.wait_player_event(
        b"onPlayerNameChanged\0",
        |record: &(u16, String, String, String)| record.0 == id && record.2 == "Hash Probe",
    )?;
    assert_eq!(renamed.1, "Named Probe");
    assert_eq!(renamed.3, "player_admin_probe");
    wait_player_status(tcp, |players| {
        players
            .iter()
            .any(|entry| entry["id"] == id && entry["name"] == "Hash Probe")
    })?;

    observer.send(&format!("player_admin_drop {id}"))?;
    player.wait_error("Named reason")?;
    let dropped: (u16, String, u32) = observer
        .wait_player_event(b"onPlayerDropped\0", |record: &(u16, String, u32)| {
            record.0 == id
        })?;
    assert_eq!(dropped.1, "Hash Probe");
    wait_player_status(tcp, |players| {
        players.len() == 1 && players[0]["id"] == observer.id
    })?;
    observer.send("player_admin_drop_self")?;
    observer.wait_error("Dropped.")?;
    Ok(())
}

fn drive_reliable_refill(tcp: SocketAddr, udp: SocketAddr) -> Result<()> {
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let guid = 660_000 + u64::from(std::process::id()) * 2;
    let mut first = PlayerPeer::connect(tcp, udp, guid)?;
    first.claim_legacy_host()?;
    let mut second = PlayerPeer::connect(tcp, udp, guid + 1)?;
    assert_ne!(first.id, second.id);
    let start = Instant::now();
    for (round, millis) in [0, 200, 750, 1250, 3500, 3750].into_iter().enumerate() {
        while start.elapsed() < Duration::from_millis(millis) {
            first.host.service()?;
            second.host.service()?;
            thread::sleep(Duration::from_millis(2));
        }
        for offset in 1..=6 {
            let sequence = round * 10 + offset;
            first.send_event("refill:input", (sequence,))?;
            second.send_event("refill:input", (sequence + 100,))?;
        }
        println!("round {round} sent at {} ms", start.elapsed().as_millis());
    }
    for (peer, base) in [(&mut first, 0), (&mut second, 100)] {
        peer.send("refill_report")?;
        let (source, received): (u16, Vec<usize>) =
            peer.wait_player_event(b"refill:result\0", |_| true)?;
        assert_eq!(source, peer.id);
        println!("peer {source} received {received:?}");
        assert_eq!(
            received,
            [1, 2, 3, 4, 21, 31, 41, 42, 43, 44].map(|n| n + base)
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated loopback FXServer with the event-refill fixture"]
fn drives_reliable_event_refill() -> Result<()> {
    let endpoint = std::env::var("FX_REFILL_ADDRESS")?.parse()?;
    drive_reliable_refill(endpoint, endpoint)
}

#[test]
fn reliable_event_refill_under_simultaneous_load() -> Result<()> {
    with_event_server(
        2,
        include_str!("fixtures/event-refill/server.cfg"),
        drive_reliable_refill,
    )
}

fn drive_population<const PLAYERS: usize, const ROUNDS: u64, const BURST: u64>(
    tcp: SocketAddr,
    udp: SocketAddr,
) -> Result<()> {
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let guid = 770_000 + u64::from(std::process::id()) * 128;
    let mut players = Vec::with_capacity(PLAYERS);
    let mut ids = std::collections::BTreeSet::new();
    for index in 0..PLAYERS {
        let mut player = PlayerPeer::connect(tcp, udp, guid + index as u64)
            .with_context(|| format!("admitting player {}", index + 1))?;
        ensure!(ids.insert(player.id), "duplicate player {}", player.id);
        if index == 0 && PLAYERS <= 32 {
            player.claim_legacy_host()?;
        }
        players.push(player);
        service_population(&mut players)?;
    }
    let start = Instant::now();
    for round in 0..ROUNDS {
        while start.elapsed() < Duration::from_millis(round * 125) {
            service_population(&mut players)?;
            thread::sleep(Duration::from_millis(2));
        }
        for player in &mut players {
            for offset in 0..BURST {
                let sequence = round * BURST + offset;
                player.send_event(
                    "refill:input",
                    (
                        u64::from(player.id) * 1000 + sequence,
                        sequence + 1 == ROUNDS * BURST,
                    ),
                )?;
            }
        }
    }
    let deadline = Instant::now() + TIMEOUT;
    let event = b"refill:result\0";
    while !ids.is_empty() {
        for player in &mut players {
            while let Some((source, received)) =
                player.poll_player_event::<(u16, Vec<u64>)>(event)?
            {
                ensure!(
                    source == player.id && ids.remove(&source),
                    "unexpected report from {source}"
                );
                let base = u64::from(source) * 1000;
                ensure!(
                    received.iter().copied().eq(base..base + ROUNDS * BURST),
                    "player {source} received {} events, first mismatch at {:?}",
                    received.len(),
                    received
                        .iter()
                        .zip(base..)
                        .position(|(value, expected)| *value != expected)
                );
            }
        }
        ensure!(Instant::now() < deadline, "missing reports from {ids:?}");
        thread::sleep(Duration::from_millis(2));
    }
    println!(
        "{PLAYERS} players, {} ordered events in {:?}",
        PLAYERS as u64 * ROUNDS * BURST,
        start.elapsed()
    );
    Ok(())
}

fn service_population(players: &mut [PlayerPeer]) -> Result<()> {
    for player in players {
        while let Some(event) = player.host.service()? {
            ensure!(
                !matches!(event, rusty_enet::Event::Disconnect { .. }),
                "player {} disconnected",
                player.id
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated loopback FXServer with matching slots and refill"]
fn drives_sustained_population_load() -> Result<()> {
    let endpoint = std::env::var("FX_REFILL_ADDRESS")?.parse()?;
    match std::env::var("FX_REFILL_PLAYERS").as_deref() {
        Ok("32") | Err(std::env::VarError::NotPresent) => {
            drive_population::<32, 240, 1>(endpoint, endpoint)
        }
        Ok("64") => drive_population::<64, 240, 1>(endpoint, endpoint),
        Ok("128") => drive_population::<128, 240, 1>(endpoint, endpoint),
        _ => anyhow::bail!("FX_REFILL_PLAYERS must be 32, 64 or 128"),
    }
}

#[test]
#[ignore = "requires FX_ONESYNC_DICTIONARY for sustained OneSync big mode"]
fn sustained_population_load() -> Result<()> {
    let dictionary = fs::canonicalize(std::env::var("FX_ONESYNC_DICTIONARY")?)?;
    ensure!(dictionary.is_file(), "missing OneSync dictionary");
    with_event_server(32, "ensure refill\n", drive_population::<32, 240, 1>)?;
    with_event_server(64, "ensure refill\n", drive_population::<64, 240, 1>)?;
    with_event_server(128, "ensure refill\n", drive_population::<128, 240, 1>)
}

#[test]
#[ignore = "requires an isolated loopback FXServer with refill and default rate limits"]
fn drives_population_load() -> Result<()> {
    let endpoint = std::env::var("FX_REFILL_ADDRESS")?.parse()?;
    drive_population::<16, 32, 4>(endpoint, endpoint)
}

#[test]
fn simultaneous_population_load_preserves_all_sequences() -> Result<()> {
    with_event_server(16, "ensure refill\n", drive_population::<16, 32, 4>)
}

fn with_event_server(
    count: usize,
    cfg: &str,
    drive: fn(SocketAddr, SocketAddr) -> Result<()>,
) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/event-refill");
    let sync = if count > 32 {
        fs::copy(
            std::env::var("FX_ONESYNC_DICTIONARY")?,
            root.join("dictionary.bin"),
        )?;
        "local_onesync = true\nlocal_onesync_big = true\nonesync_dictionary = 'dictionary.bin'\n"
    } else {
        ""
    };
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\n{sync}max_clients = {count}\nresources_dir = '{}'\n",
            fixtures.join("resources").display()
        ),
    )?;
    fs::write(root.join("server.cfg"), cfg)?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    drive(tcp, udp)?;
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires an isolated stock FXServer with the temporary ban fixture"]
fn drives_stock_lan_temporary_ban() -> Result<()> {
    let endpoint: SocketAddr = std::env::var("FX_TEMP_BAN_ADDRESS")?.parse()?;
    ensure!(endpoint.ip().is_loopback(), "fixture is loopback-only");
    drive_temporary_ban(endpoint)
}

fn drive_temporary_ban(endpoint: SocketAddr) -> Result<()> {
    let guid = 600_000 + u64::from(std::process::id()) * 2;
    let mut observer = PlayerPeer::connect(endpoint, endpoint, guid)?;
    observer.claim_legacy_host()?;
    let player = PlayerPeer::connect(endpoint, endpoint, guid + 1)?;
    observer.send(&format!("observe_temp_ban {}", player.id))?;
    let result: (bool, bool, i32, i32, i32) =
        observer.wait_player_event(b"temporary_ban:observed\0", |_| true)?;
    assert_eq!(result, (false, false, 1, 1, 1));
    wait_player_status(endpoint, |players| {
        players.iter().any(|entry| entry["id"] == player.id)
    })?;
    Ok(())
}

#[test]
#[ignore = "requires an isolated stock FXServer with the extended commerce fixture"]
fn drives_stock_lan_extended_commerce() -> Result<()> {
    let endpoint: SocketAddr = std::env::var("FX_EXT_COMMERCE_ADDRESS")?.parse()?;
    ensure!(endpoint.ip().is_loopback(), "fixture is loopback-only");
    drive_extended_commerce(endpoint)
}

fn drive_extended_commerce(endpoint: SocketAddr) -> Result<()> {
    let guid = 650_000 + u64::from(std::process::id()) * 2;
    let mut player = PlayerPeer::connect(endpoint, endpoint, guid)?;
    player.claim_legacy_host()?;
    player.send("probe_extended_commerce")?;
    let (observed,): (bool,) =
        player.wait_player_event(b"extended_commerce:completed\0", |_| true)?;
    assert!(observed);
    Ok(())
}

#[test]
#[ignore = "requires an isolated stock FXServer with the player token fixture"]
fn drives_stock_lan_player_token_queries() -> Result<()> {
    let endpoint: SocketAddr = std::env::var("FX_PLAYER_TOKEN_ADDRESS")?.parse()?;
    ensure!(endpoint.ip().is_loopback(), "fixture is loopback-only");
    drive_player_tokens(endpoint)
}

fn drive_player_tokens(endpoint: SocketAddr) -> Result<()> {
    let guid = 650_000 + u64::from(std::process::id()) * 2;
    let mut host = PlayerPeer::connect(endpoint, endpoint, guid)?;
    host.claim_legacy_host()?;
    let mut player = PlayerPeer::connect(endpoint, endpoint, guid + 1)?;
    player.send("observe_player_tokens")?;
    let complete: (bool,) = player.wait_player_event(b"player_tokens:complete\0", |_| true)?;
    assert_eq!(complete, (true,));
    Ok(())
}

#[test]
#[ignore = "requires an isolated FXServer instance with the player administration fixture"]
fn drives_stock_player_administration() -> Result<()> {
    drive_player_administration(
        std::env::var("FX_ADMIN_TCP")?.parse()?,
        std::env::var("FX_ADMIN_UDP")?.parse()?,
    )
}

#[test]
fn signed_temporary_ban_stops_deferred_admission() -> Result<()> {
    let vectors: Value = serde_json::from_str(include_str!("fixtures/audit-ticket.json"))?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resource = root.join("resources/admission");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        resource.join("probe.lua"),
        r#"
        AddEventHandler('playerConnecting', function(name)
            if name == 'Blocked' then
                assert(TempBanPlayer(source, 'fixture reason') == false)
            end
        end)
    "#,
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nstart_resources = ['admission']\n[convars]\nsv_lan = 'false'\n",
    )?;
    let mut server = Server::launch_with_env(
        root,
        &["server.toml"],
        &[
            ("CFX_SERVER_ID", "fixture"),
            ("CFX_TICKET_PUBLIC_KEY", vectors["key"].as_str().unwrap()),
        ],
    )?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let address = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let request = form_urlencoded::Serializer::new(
        "method=initConnect&name=Blocked&guid=42&protocol=12&gameName=gta5&gameBuild=3889"
            .to_string(),
    )
    .append_pair("cfxTicket2", vectors["linked"].as_str().unwrap())
    .finish();
    let reply = info(address, "/client", &request)?;
    assert_eq!(
        reply["error"],
        "You are temporarily banned from this server. fixture reason"
    );
    assert!(reply.get("token").is_none());
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
fn compares_lan_temporary_ban_with_stock() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/temporary-player-ban");
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nresources_dir = '{}'\nstart_resources = ['temp_ban_probe']\n[convars]\nsv_playersToken = 'player-admin-fixture'\n",
            fixture.display()
        ),
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let endpoint = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    drive_temporary_ban(endpoint)?;
    server.wait_for(root, "TEMP-BAN|false|false|1|1|1")?;
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
fn compares_lan_tokens_and_commerce_with_stock() -> Result<()> {
    for (fixture, resource, prefix, drive) in [
        (
            "extended-commerce",
            "extended_commerce_probe",
            "EXT-COMMERCE|",
            drive_extended_commerce as fn(SocketAddr) -> Result<()>,
        ),
        (
            "player-token-availability",
            "player_token_probe",
            "PLAYER-TOKEN|",
            drive_player_tokens,
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture);
        fs::write(
            root.join("server.toml"),
            format!(
                "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nresources_dir = '{}'\nstart_resources = ['{resource}']\n",
                fixtures.display()
            ),
        )?;
        let mut server = Server::launch(root, &["server.toml"])?;
        let log = server.wait_for(root, "UDP discovery listening on ")?;
        let endpoint = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
        if fixture == "extended-commerce" {
            server.wait_for(root, "EXT-COMMERCE|missing|done")?;
        }
        drive(endpoint)
            .with_context(|| fs::read_to_string(root.join("server.log")).unwrap_or_default())?;
        let stock = fs::read_to_string(fixtures.join("stock.log"))?;
        let log = server.wait_for(root, stock.lines().last().unwrap())?;
        let actual: Vec<_> = log
            .lines()
            .filter_map(|line| line.find(prefix).map(|start| &line[start..]))
            .collect();
        assert_eq!(actual, stock.lines().collect::<Vec<_>>());
    }
    Ok(())
}

#[test]
fn renames_and_drops_admitted_players_through_lua() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/player-administration");
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 8\nresources_dir = '{}'\nstart_resources = ['player_admin_probe']\n",
            fixtures.display()
        ),
    )?;
    fs::write(
        root.join("player-admin.cfg"),
        "set sv_playersToken player-admin-fixture\n",
    )?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "player-admin.cfg"])?;
    server.wait_for(root, "PLAYER-ADMIN|ready|")?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    drive_player_administration(tcp, udp)
        .with_context(|| fs::read_to_string(root.join("server.log")).unwrap_or_default())?;
    let log = server.wait_for(root, "PLAYER-ADMIN|done|")?;
    let actual: Vec<_> = log
        .lines()
        .filter_map(|line| line.find("PLAYER-ADMIN|").map(|index| &line[index..]))
        .collect();
    let expected: Vec<_> = include_str!("fixtures/player-administration/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, expected);
    server.send("quit")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[cfg(windows)]
#[ignore = "requires FX_CLASSIC_REFERENCE and .NET Framework 4 csc"]
fn managed_events_and_background_work_follow_the_resource_lifetime() -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::{fmt::Write as _, path::PathBuf};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let csc = PathBuf::from(std::env::var("SystemRoot")?)
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let fixture = Path::new(r"tests\fixtures\mono_cross");
    let core = root.join("CitizenFX.Core.Server.dll");
    let host = root.join("Host.exe");
    let dll = root.join("Cross.net.dll");
    let reference = PathBuf::from(std::env::var("FX_CLASSIC_REFERENCE")?);
    for (source, output, dependency) in [
        (PathBuf::from(r"tools\managed\Core.cs"), &core, None),
        (PathBuf::from(r"tools\managed\Host.cs"), &host, Some(&core)),
        (fixture.join("Cross.cs"), &dll, Some(&reference)),
    ] {
        let mut compiler = Command::new(&csc);
        compiler
            .arg("/nologo")
            .arg(format!("/out:{}", output.display()));
        if output != &host {
            compiler.arg("/target:library");
        }
        if let Some(path) = dependency {
            compiler.arg(format!("/r:{}", path.display()));
        }
        ensure!(
            compiler.arg(&source).status()?.success(),
            "failed to compile {}",
            source.display()
        );
    }
    let mut digest = String::new();
    for byte in Sha256::digest(fs::read(&dll)?) {
        write!(digest, "{byte:02x}")?;
    }
    for name in ["managed_receiver", "managed_sender"] {
        let target = root.join("resources").join(name);
        fs::create_dir_all(&target)?;
        fs::copy(
            fixture.join("fxmanifest.lua"),
            target.join("fxmanifest.lua"),
        )?;
        fs::copy(&dll, target.join("Cross.net.dll"))?;
    }
    fs::copy(fixture.join("server.cfg"), root.join("server.cfg"))?;
    fs::write(
        root.join("server.toml"),
        format!(
            "bind='127.0.0.1:0'\n[managed]\nhost='{}'\nassemblies={{managed_sender='{digest}',managed_receiver='{digest}'}}\n",
            host.display()
        ),
    )?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
    let late = "CHECK|late|42";
    server.wait_for(root, late)?;
    let reply = "CHECK|reply|managed_receiver|42";
    for count in 2..=3 {
        server.send("restart managed_sender")?;
        server.wait_for_count(root, reply, count)?;
    }
    server.send("stop managed_sender")?;
    thread::sleep(Duration::from_secs(3));
    server.send("quit")?;
    assert!(server.exit()?.success());
    let log = fs::read_to_string(root.join("server.log"))?;
    let actual = log
        .lines()
        .filter_map(|line| line.find("CHECK|").map(|index| &line[index..]))
        .collect::<Vec<_>>();
    let hash = "CHECK|hash|-1216765807";
    let received = "CHECK|received|managed_sender|sample|21|True";
    assert_eq!(
        actual,
        [
            hash, received, reply, late, hash, received, reply, hash, received, reply
        ]
    );
    Ok(())
}

#[test]
fn closes_idle_and_partial_requests_then_accepts_a_reconnect() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    fs::create_dir(root.join("resources"))?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\n[convars]\nsv_tcpConnectionTimeoutSeconds = '1'\n",
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "HTTP status listening on ")?;
    let address = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let mut idle = TcpStream::connect(address)?;
    let mut partial = TcpStream::connect(address)?;
    partial.write_all(b"GET /info.json HTTP/1.1\r\nHost: localhost\r\n")?;
    for socket in [&mut idle, &mut partial] {
        socket.set_read_timeout(Some(Duration::from_secs(4)))?;
        assert_eq!(socket.read(&mut [0; 1])?, 0);
    }
    assert_eq!(info(address, "/dynamic.json", "")?["clients"], 0);
    Ok(())
}

#[test]
fn caps_tcp_connections_by_source_across_listeners() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    fs::create_dir(root.join("resources"))?;
    fs::write(
        root.join("server.toml"),
        "tcp_endpoints = ['[::1]:0', '[::1]:0']\nudp_endpoints = ['[::1]:0']\n[convars]\nnet_tcpConnLimit = '1'\n",
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let addresses = addresses(&log, "FxServer-Rust HTTP status listening on http://")?;
    assert_eq!(addresses.len(), 2);

    let mut first = TcpStream::connect_timeout(&addresses[0], TIMEOUT)?;
    first.set_read_timeout(Some(TIMEOUT))?;
    first.write_all(b"GET /dynamic.json HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
    let mut header = [0; 15];
    first.read_exact(&mut header)?;
    assert_eq!(&header, b"HTTP/1.1 200 OK");

    let mut excess = TcpStream::connect_timeout(&addresses[1], TIMEOUT)?;
    excess.set_read_timeout(Some(TIMEOUT))?;
    match excess.read(&mut [0]) {
        Ok(0) => {}
        Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
        other => panic!("expected source connection limit to close the socket: {other:?}"),
    }

    first.shutdown(std::net::Shutdown::Write)?;
    let mut remaining = Vec::new();
    first.read_to_end(&mut remaining)?;
    assert_eq!(info(addresses[1], "/dynamic.json", "")?["clients"], 0);
    Ok(())
}

#[test]
fn routes_authenticated_loopback_rcon_to_the_console_on_both_udp_paths() -> Result<()> {
    for local_game in [false, true] {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let probe = root.join("resources/probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            probe.join("probe.lua"),
            "RegisterCommand('fixturecheck',function(src,args) print('CHECK|rcon|'..src..'|'..args[1]..'|'..GetConvar('rcon_password','hidden')) end,true)",
        )?;
        fs::write(
            root.join("server.toml"),
            format!("bind = '127.0.0.1:0'\nlocal_game = {local_game}\n"),
        )?;
        fs::write(
            root.join("server.cfg"),
            "set rcon_password local-test-only\nensure probe\n",
        )?;
        let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
        let log = server.wait_for(root, "UDP discovery listening on ")?;
        let address = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.connect(address)?;
        let query = |line: &str| -> Result<String> {
            socket.send(&[b"\xff\xff\xff\xffrcon ", line.as_bytes()].concat())?;
            let mut packet = [0; 4096];
            let len = socket.recv(&mut packet)?;
            let reply = packet[..len]
                .strip_prefix(b"\xff\xff\xff\xffprint ")
                .context("invalid RCON framing")?;
            Ok(std::str::from_utf8(reply)?.to_owned())
        };
        assert_eq!(query("wrong fixturecheck denied")?, "Invalid password.\n");
        assert_eq!(
            query("local-test-only fixturecheck hello\n")?,
            "CHECK|rcon|0|hello|hidden\n"
        );
        assert_eq!(
            query("local-test-only unknown_fixture")?,
            "No such command unknown_fixture.\n"
        );
        server.send("set rcon_password \"\"; fixturecheck disabled")?;
        let log = server.wait_for(root, "CHECK|rcon|0|disabled|hidden")?;
        assert!(!log.contains("local-test-only"));
        assert!(!log.contains("CHECK|rcon|0|denied"));
        assert_eq!(
            query("local-test-only fixturecheck hello")?,
            "The server must set rcon_password to be able to use this command.\n"
        );
    }
    Ok(())
}

#[test]
fn enables_udp_status_live_without_exposing_private_convars() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    fs::create_dir(root.join("resources"))?;
    fs::write(root.join("server.toml"), "bind = '127.0.0.1:0'\n")?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let address = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(Duration::from_millis(300)))?;
    socket.connect(address)?;
    let mut packet = [0; 4096];
    let query = b"\xff\xff\xff\xffgetstatus challenge";
    socket.send(query)?;
    assert!(matches!(
        socket.recv(&mut packet).unwrap_err().kind(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock
    ));

    server.send("set hidden_status_marker private; sets visible_status_marker public; set sv_enableGetStatus true")?;
    let deadline = Instant::now() + TIMEOUT;
    let reply = loop {
        socket.send(query)?;
        match socket.recv(&mut packet) {
            Ok(length) => break &packet[..length],
            Err(error)
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
                    && Instant::now() < deadline => {}
            Err(error) => return Err(error).context("enabled UDP status did not reply"),
        }
    };
    let body = reply
        .strip_prefix(b"\xff\xff\xff\xffstatusResponse\n")
        .context("invalid UDP status framing")?;
    let (header, server_info) = std::str::from_utf8(body)?
        .split_once('\n')
        .context("missing UDP status header")?;
    assert!(header.starts_with("\\sv_maxclients\\"));
    assert!(header.ends_with("\\clients\\0"));
    assert!(server_info.contains("\\visible_status_marker\\public"));
    assert!(!server_info.contains("hidden_status_marker"));
    assert!(!server_info.contains("challenge"));
    Ok(())
}

#[test]
fn matches_stock_typed_reads_after_live_console_assignments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resource = root.join("resources/typed_convars");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        include_str!("fixtures/live-typed-convars/probe.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['typed_convars']\n",
    )?;
    let (mut server, cases) = (
        Server::launch(root, &["server.toml"])?,
        serde_json::from_str::<Vec<(String, String)>>(include_str!(
            "fixtures/live-typed-convars/cases.json"
        ))?,
    );
    server.wait_for(root, "HTTP status listening on ")?;
    server.send("typed_convar_read missing never_set_fixture")?;
    let mut log = server.wait_for(root, "TYPED-LIVE|missing|")?;
    for (label, value) in cases {
        server.send(&format!(
            "set typed_fixture \"{value}\"; typed_convar_read {label} typed_fixture"
        ))?;
        log = server.wait_for(root, &format!("TYPED-LIVE|{label}|"))?;
    }
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("TYPED-LIVE|"))
        .collect();
    let stock: Vec<_> = include_str!("fixtures/live-typed-convars/expected.log")
        .lines()
        .collect();
    assert_eq!(actual, stock);
    server.send("quit typed-convars-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
fn publishes_live_status_and_protects_connected_player_details() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 8\nresources_dir = '{FIXTURES}'\nstart_resources = ['admin_owner']\n"
        ),
    )?;
    fs::write(
        root.join("server.cfg"),
        "set sv_playersToken \"fixture token\"\n",
    )?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let base = info(tcp, "/info.json", "")?;
    let client = PlayerPeer::connect(tcp, udp, 424242)?;
    let public = serde_json::json!([{"id": 0, "name": "Player", "identifiers": [],
        "endpoint": "127.0.0.1", "ping": 0}]);
    assert_eq!(info(tcp, "/players.json", "")?, public);
    assert_eq!(info(tcp, "/players.json?token=wrong", "")?, public);
    let authenticated = info(tcp, "/players.json?token=fixture%20token", "")?;
    assert_eq!(authenticated[0]["id"], client.id);
    assert_eq!(authenticated[0]["name"], "Administration Probe");
    assert_eq!(
        authenticated[0]["identifiers"],
        serde_json::json!(["ip:127.0.0.1"])
    );
    assert_eq!(authenticated[0]["endpoint"], "127.0.0.1");

    server.send(
        "sets status_fixture changed; set sv_hostname \"Updated status\"; stop admin_owner",
    )?;
    server.wait_for(root, "ADMIN|owner-stop|")?;
    server.send("set sv_playersToken replacement; sets status_token_rotated yes")?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let updated = info(tcp, "/info.json", "")?;
        if updated["vars"]["status_fixture"] == "changed"
            && updated["vars"]["status_token_rotated"] == "yes"
            && !updated["resources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == "admin_owner")
        {
            assert_ne!(updated["version"], base["version"]);
            assert!(updated["vars"].get("sv_playersToken").is_none());
            assert!(updated["vars"].get("sv_hostname").is_none());
            let dynamic = info(tcp, "/dynamic.json", "")?;
            assert_eq!(
                dynamic["iv"],
                updated["version"].as_u64().unwrap().to_string()
            );
            assert_eq!(dynamic["hostname"], "Updated status");
            assert_eq!(dynamic["clients"], 1);
            break;
        }
        ensure!(Instant::now() < deadline, "published status did not change");
        thread::sleep(Duration::from_millis(5));
    }
    let accepted = http_json(tcp, "/players.json", "", "X-Players-Token: replacement\r\n")?;
    assert_eq!(accepted[0]["id"], client.id);
    assert_eq!(
        info(tcp, "/players.json?token=fixture%20token", "")?,
        public
    );
    server.send("quit status-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires an isolated legacy FXServer or Rust instance"]
fn drives_host_id_comparison_peers() -> Result<()> {
    let tcp: SocketAddr = std::env::var("FX_ADMIN_TCP")?.parse()?;
    let udp: SocketAddr = std::env::var("FX_ADMIN_UDP")?.parse()?;
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let mut first = PlayerPeer::connect(tcp, udp, 424242)?;
    first.claim_legacy_host()?;
    let until = Instant::now() + Duration::from_millis(350);
    while Instant::now() < until {
        first.host.service()?;
        thread::sleep(Duration::from_millis(5));
    }
    let mut second = PlayerPeer::connect(tcp, udp, 424243)?;
    first.host.peer_mut(first.peer).disconnect_now(0);
    first.host.flush();
    let until = Instant::now() + Duration::from_millis(350);
    while Instant::now() < until {
        second.host.service()?;
        thread::sleep(Duration::from_millis(5));
    }
    second.claim_legacy_host()?;
    let until = Instant::now() + Duration::from_millis(350);
    while Instant::now() < until {
        second.host.service()?;
        thread::sleep(Duration::from_millis(5));
    }
    second.host.peer_mut(second.peer).disconnect_now(0);
    second.host.flush();
    Ok(())
}

#[test]
#[ignore = "requires an isolated FXServer instance and the live status comparison driver"]
fn drives_public_status_comparison_peer() -> Result<()> {
    let tcp: SocketAddr = std::env::var("FX_ADMIN_TCP")?.parse()?;
    let udp: SocketAddr = std::env::var("FX_ADMIN_UDP")?.parse()?;
    ensure!(
        tcp.ip().is_loopback() && udp.ip().is_loopback(),
        "fixture is loopback-only"
    );
    let directory = std::path::PathBuf::from(
        std::env::var_os("FX_ADMIN_STEPS").context("missing comparison directory")?,
    );
    let mut peer = PlayerPeer::connect(tcp, udp, 424242)?;
    fs::write(directory.join("joined"), peer.id.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !directory.join("drop").is_file() {
        peer.host.service()?;
        ensure!(
            Instant::now() < deadline,
            "HTTP status comparison did not finish"
        );
        thread::sleep(Duration::from_millis(5));
    }
    peer.host.peer_mut(peer.peer).disconnect_now(0);
    peer.host.flush();
    Ok(())
}

#[test]
fn matches_stock_live_convar_permissions_and_listener_cleanup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for resource in ["convar_trusted", "convar_guest"] {
        let directory = root.join("resources").join(resource);
        fs::create_dir_all(&directory)?;
        fs::write(
            directory.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            directory.join("probe.lua"),
            include_str!("fixtures/live-convars/probe.lua"),
        )?;
    }
    fs::write(root.join("server.toml"), "bind = '127.0.0.1:0'\n")?;
    fs::write(
        root.join("server.cfg"),
        "add_convar_permission convar_trusted read probe_hidden\nset probe_hidden 1\nensure convar_trusted\nensure convar_guest\n",
    )?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
    let log = server.wait_for(root, "HTTP status listening on ")?;
    let address = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];

    for command in [
        "set probe_public 7",
        "set probe_hidden 2",
        "convar_trusted_read one",
        "convar_guest_read one",
        "convar_trusted_hidden 3",
        "convar_guest_hidden 4",
        "stop convar_guest",
        "sets probe_public 8",
        "start convar_guest",
        "setr probe_public 9",
        "convar_trusted_replicate 10",
        "convar_trusted_replicate 11 hash",
        "convar_trusted_read two",
        "add_convar_permission convar_guest read probe_hidden",
        "convar_guest_read late",
        "convar_trusted_server_info 12",
    ] {
        server.send(command)?;
    }
    let log = server.wait_for(root, "CONVAR-LIVE|server-info|convar_trusted|12")?;
    let actual: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("CONVAR-LIVE|"))
        .collect();
    let stock: Vec<_> = include_str!("fixtures/live-convars/expected.log")
        .lines()
        .filter(|line| line.starts_with("CONVAR-LIVE|"))
        .collect();
    assert_eq!(actual, stock);
    let vars = &info(address, "/info.json", "")?["vars"];
    assert_eq!(vars["probe_public"], "11");
    assert_eq!(vars["probe_info_named"], "12");
    assert!(vars.get("probe_hidden").is_none());
    server.send("quit convar-listener-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

fn check_connection_metrics(log: &str, first: u16, second: u16) -> Result<()> {
    let rows = log
        .lines()
        .filter_map(|line| line.strip_prefix("DROP-METRICS|"))
        .collect::<Vec<_>>();
    let stages = [
        ("connecting", None),
        ("previous", None),
        ("joined", Some(first)),
        ("connecting", None),
        ("previous", None),
        ("joined", Some(second)),
        ("dropped", Some(second)),
        ("after", Some(second)),
    ];
    assert_eq!(rows.len(), stages.len(), "{log}");
    let mut temporary = None;
    for (row, (stage, player)) in rows.into_iter().zip(stages) {
        println!("DROP-METRICS|{row}");
        let fields = row.split('|').collect::<Vec<_>>();
        let [phase, id, named, ping, raw_ping, age, raw_age] = fields[..] else {
            anyhow::bail!("unexpected metrics row: {row}");
        };
        assert_eq!(phase, stage);
        let id = id.parse::<u32>()?;
        if let Some(player) = player {
            assert_eq!(id, u32::from(player));
        } else if stage == "connecting" {
            assert!(id > u32::from(u16::MAX));
            temporary = Some(id);
        } else {
            assert_eq!(temporary.take(), Some(id));
        }
        assert_eq!(
            named.parse::<bool>()?,
            !matches!(stage, "previous" | "after")
        );
        for (ping, age) in [(ping, age), (raw_ping, raw_age)] {
            let pair = (ping.parse::<i32>()?, age.parse::<i32>()?);
            if matches!(stage, "joined" | "dropped") {
                assert!(matches!(pair, (-1..=1000, 0..=8000)), "{row}");
            } else {
                assert_eq!(pair, (0, i32::MAX), "{row}");
            }
        }
    }
    Ok(())
}

#[test]
fn hides_departing_player_from_enumeration_before_clearing_player_details() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resource = root.join("resources/roster");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'roster.lua', 'metrics.lua'}\n",
    )?;
    fs::copy(
        Path::new(FIXTURES).join("roster.lua"),
        resource.join("roster.lua"),
    )?;
    fs::write(
        resource.join("metrics.lua"),
        include_str!("fixtures/player-sync-positions/drop_position/metrics.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 8\nstart_resources = ['roster']\n",
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut first = PlayerPeer::connect(tcp, udp, 424241)?;
    server.wait_for(
        root,
        &format!("ROSTER|join|{}|string|1|true|true", first.id),
    )?;
    first.claim_legacy_host()?;
    let mut second = PlayerPeer::connect(tcp, udp, 424242)?;
    server.wait_for(
        root,
        &format!("ROSTER|join|{}|string|2|true|true", second.id),
    )?;

    let mut packet = rage_hash("msgIQuit").to_le_bytes().to_vec();
    packet.extend_from_slice(b"Fixture exit\0");
    second
        .host
        .peer_mut(second.peer)
        .send(0, &Packet::reliable(packet))?;
    second.host.flush();
    let dropped = format!(
        "ROSTER|drop|{}|1|false|true|__cfx_internal:client|2|Fixture exit",
        second.id,
    );
    server.wait_for(root, &dropped)?;
    server.send(&format!("roster_after {}", second.id))?;
    server.wait_for(root, &format!("ROSTER|after|{}|1|false|false", second.id))?;

    server.send(&format!("drop_metrics {}", second.id))?;
    let log = server.wait_for(root, "DROP-METRICS|after|")?;
    check_connection_metrics(&log, first.id, second.id)?;

    let reconnected = PlayerPeer::connect(tcp, udp, 424242)?;
    let log = server.wait_for(
        root,
        &format!("ROSTER|join|{}|string|2|true|true", reconnected.id),
    )?;
    assert_eq!(log.matches(&dropped).count(), 1);
    let joined = format!("ROSTER|join|{}|string|2|true|true", reconnected.id);
    let log = if reconnected.id == second.id {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let log = fs::read_to_string(root.join("server.log"))?;
            if log.matches(&joined).count() == 2 {
                break log;
            }
            ensure!(Instant::now() < deadline, "missing rejoin event: {log}");
            thread::sleep(Duration::from_millis(10));
        }
    } else {
        log
    };
    assert!(log.rfind(&joined) > log.find(&dropped));
    server.send("quit roster-fixture")?;
    assert!(server.exit()?.success());
    let log = fs::read_to_string(root.join("server.log"))?;
    for player in [first.id, reconnected.id] {
        let prefix = format!("ROSTER|drop|{player}|");
        assert!(log.lines().any(|line| {
            line.starts_with(&prefix)
                && line.ends_with(
                    "|false|true|__cfx_internal:server|7|Server shutting down: roster-fixture",
                )
        }));
    }
    Ok(())
}

#[test]
fn replicates_startup_and_live_convars_to_admitted_peers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 8\n",
    )?;
    fs::write(
        root.join("server.cfg"),
        "setr example_boot 5\nset example_hidden 22\n",
    )?;
    let mut server = Server::launch(root, &["server.toml", "+exec", "server.cfg"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut first = PlayerPeer::connect(tcp, udp, 424242)?;
    let initial = first.wait_convars("example_boot", "5")?;
    assert!(!initial.contains_key("example_hidden"));

    server.send("setr example_live 7")?;
    assert_eq!(
        first.wait_convars("example_live", "7")?,
        BTreeMap::from([("example_live".to_owned(), "7".to_owned())])
    );
    server.send("set example_live 8")?;
    first.wait_convars("example_live", "8")?;

    first.claim_legacy_host()?;
    let mut second = PlayerPeer::connect(tcp, udp, 424243)?;
    let joining = second.wait_convars("example_live", "8")?;
    assert_eq!(joining.get("example_boot").map(String::as_str), Some("5"));
    assert!(!joining.contains_key("example_hidden"));
    server.send("quit replication-fixture")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires an isolated FXServer instance and the live convar comparison driver"]
fn drives_replicated_convar_comparison_peer() -> Result<()> {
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
    let initial = player.wait_convars("probe_boot", "5")?;
    assert!(!initial.contains_key("probe_hidden"));
    assert!(!initial.contains_key("probe_public"));
    fs::write(directory.join("joined-first"), "5")?;
    for (name, value) in [("console", "9"), ("named", "10"), ("hash", "11")] {
        let snapshot = player.wait_convars("probe_public", value)?;
        assert!(!snapshot.contains_key("probe_hidden"));
        fs::write(directory.join(name), value)?;
    }
    player.claim_legacy_host()?;
    let mut second = PlayerPeer::connect(tcp, udp, 424243)?;
    let snapshot = second.wait_convars("probe_public", "11")?;
    assert_eq!(snapshot.get("probe_boot").map(String::as_str), Some("5"));
    assert!(!snapshot.contains_key("probe_hidden"));
    fs::write(directory.join("joined-second"), "5,11")?;
    Ok(())
}

fn prepare_node_probe(root: &Path, script: &str, convars: &str) -> Result<()> {
    let probe = root.join("resources/probe");
    fs::create_dir_all(&probe)?;
    fs::write(probe.join("test.js"), script)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nnode_version '22'\nserver_script 'test.js'",
    )?;
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nnode_executable = {node}\nstart_resources = ['probe']\n[convars]\n{convars}\n"
        ),
    )?;
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_files_and_loopback_network_match_stock() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    prepare_node_probe(root, include_str!("fixtures/node_io.js"), "")?;
    let probe = root.join("resources/probe");
    let other = root.join("resources/other");
    fs::create_dir_all(&other)?;
    fs::write(root.join("data.txt"), "server")?;
    fs::write(other.join("data.txt"), "other")?;
    fs::write(probe.join("data.txt"), "resource")?;
    let expected = [
        "cwd|false",
        "abs|resource",
        "rel|ERR_ACCESS_DENIED",
        "mount|ERR_ACCESS_DENIED",
        "write|00ff",
        "dir|true",
        "recursive-sync|sub,sub/item",
        "recursive-cb|sub,sub/item",
        "recursive-entries|sub/item:f,sub:d",
        "opendir-sync|sub/item:f,sub:d",
        "opendir-async|sub/item:f,sub:d",
        "recursive-denied|ERR_ACCESS_DENIED",
        "relwrite|ERR_ACCESS_DENIED",
        "other|ERR_ACCESS_DENIED",
        "js|true",
        "missing|ENOENT",
        "stat|8",
        "fetch|function",
        "exists|ERR_ACCESS_DENIED",
        "fd|resource",
        "denied-result|ERR_ACCESS_DENIED",
        "denied-cb|sent",
        "realpath|probe",
        "net|function",
        "http|hello",
        "promises|4",
        "stream|41004243",
        "dns|127.0.0.1",
        "dns-timeout-cb|ETIMEOUT",
        "dns-timeout-promise|ETIMEOUT",
        "dns-packets|2",
        "udp|pong",
        "cb|4",
        "tcp|ping",
        "fetch-result|ok",
    ];
    for _ in 0..2 {
        let mut server = Server::launch(root, &["server.toml"])?;
        let log = server.wait_for_count(root, "PROBE|", expected.len() + 1)?;
        for item in expected {
            ensure!(
                log.lines()
                    .any(|line| line.ends_with(&format!("PROBE|{item}"))),
                "{item} missing in {log}"
            );
        }
        ensure!(log.find("PROBE|denied-result") < log.find("PROBE|denied-cb"));
        server.send("quit")?;
        ensure!(server.exit()?.success());
        assert_eq!(fs::read(probe.join("renamed.bin"))?, b"A\0BC");
        assert!(!root.join("relative.txt").exists());
        assert!(!probe.join("relative.txt").exists());
        fs::remove_dir_all(probe.join("nested"))?;
        fs::remove_file(probe.join("renamed.bin"))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_raw_events_keep_network_bytes_and_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resources =
        toml::Value::String(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures").into());
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nnode_executable = {node}\nresources_dir = {resources}\nstart_resources = ['raw_event_wire']\n"
        ),
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut peer = PlayerPeer::connect(tcp, udp, 424242)?;
    let payload = [0xdc, 0, 2, 0xcd, 0, 7, 0xc4, 3, 0, 255, 65];
    peer.send_event_bytes("probe:private", &payload)?;
    peer.send_event_bytes("probe:raw", &payload)?;
    server.wait_for(root, "argc|2")?;
    let log = server.wait_for(root, &format!("decoded|{}|7|0,255,65", peer.id))?;
    let expected = format!("wire|{0}|{0}|220,0,2,205,0,7,196,3,0,255,65", peer.id);
    assert_eq!(log.matches(&expected).count(), 1, "{log}");
    assert!(log.find(&expected) < log.find("decoded|"), "{log}");
    assert!(!log.contains("unexpected private delivery"), "{log}");
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resource_restart_cancels_pending_http_request() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    prepare_node_probe(
        root,
        include_str!("fixtures/node_http_restart.js"),
        &format!("node_test_port = '{port}'"),
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let accept = |server: &mut Server, count| -> Result<TcpStream> {
        server.wait_for_count(root, "PROBE|http-sent", count)?;
        let (mut client, _) = listener.accept()?;
        client.set_nonblocking(false)?;
        client.set_read_timeout(Some(TIMEOUT))?;
        let mut header = [0; 8192];
        let mut used = 0;
        while !header[..used].ends_with(b"\r\n\r\n") {
            let n = client.read(&mut header[used..])?;
            ensure!(n > 0, "missing or oversized HTTP request headers");
            used += n;
        }
        ensure!(header.starts_with(b"GET /pending HTTP/1.1\r\n"));
        Ok(client)
    };
    let mut pending = accept(&mut server, 1)?;
    server.send("restart probe")?;
    let mut fresh = accept(&mut server, 2)?;
    match pending.read(&mut [0]) {
        Ok(0) => {}
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        result => anyhow::bail!("pending HTTP connection still open after restart: {result:?}"),
    }
    fresh.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")?;
    let log = server.wait_for(root, "PROBE|http-result|ok")?;
    ensure!(!log.contains("PROBE|http-error"));
    ensure!(log.matches("PROBE|http-result|").count() == 1);
    server.send("quit")?;
    ensure!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE and SCREENCAPTURE_RESOURCE pointing to the extracted server bundle"]
fn screencapture_upload_reaches_lua_through_the_server_bundle() -> Result<()> {
    check_capture_upload("screencapture", "game/dist/server.js", false)?;
    check_capture_upload("custom_capture", "src/main.js", true)
}

fn check_capture_upload(name: &str, entry: &str, modified: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!("bind = '127.0.0.1:0'\nlocal_game = true\nnode_executable = {node}\n"),
    )?;
    let capture = root.join("resources").join(name);
    let probe = root.join("resources/probe");
    fs::create_dir_all(capture.join(entry).parent().unwrap())?;
    fs::create_dir_all(&probe)?;
    let source = std::path::PathBuf::from(std::env::var("SCREENCAPTURE_RESOURCE")?);
    let mut bundle = fs::read(source.join("game/dist/server.js"))?;
    let extra = if modified {
        bundle.extend_from_slice(b"\nvoid require('node:crypto').randomBytes(8);\n");
        fs::write(capture.join("init.js"), "require('./helper.js')")?;
        fs::write(capture.join("helper.js"), "require('crypto').randomUUID()")?;
        "version 'custom-local'\nserver_script 'init.js'\n"
    } else {
        ""
    };
    fs::write(capture.join(entry), bundle)?;
    let manifest = "fx_version 'cerulean'\ngame 'gta5'\n";
    fs::write(
        capture.join("fxmanifest.lua"),
        format!(
            "{manifest}provide 'screenshot-basic'\nnode_version '22'\n{extra}server_script '{entry}'"
        ),
    )?;
    fs::write(
        probe.join("fxmanifest.lua"),
        format!("{manifest}dependency 'screenshot-basic'\nserver_script 'server.lua'"),
    )?;
    fs::write(
        probe.join("server.lua"),
        r#"
        RegisterNetEvent('probe:request', function()
            local player = source
            exports['screenshot-basic']:requestClientScreenshot(player, {encoding='png'}, function(err, data)
                TriggerClientEvent('probe:reply', player, err, #data, data:sub(1,30), data:sub(-8))
            end)
        end)
    "#,
    )?;
    let mut server = Server::launch(root, &["server.toml", "+ensure", "probe"])?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut peer = PlayerPeer::connect(tcp, udp, 424242)?;
    peer.send_event("probe:request", (1,))?;
    let (token, _, format): (String, Value, String) =
        peer.wait_player_event(b"screencapture:captureScreen\0", |_| true)?;
    assert_eq!(format, "base64");
    let mut body = b"--probe\r\nContent-Disposition: form-data; name=\"file\"; filename=\"frame.png\"\r\nContent-Type: image/png\r\n\r\n".to_vec();
    let payload = b"\x89PNG\0\xff".repeat(21846);
    body.extend_from_slice(&payload);
    body.extend_from_slice(b"\r\n--probe--\r\n");
    let upload = || -> Result<String> {
        let mut socket = TcpStream::connect(tcp)?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            socket,
            "POST /{name}/upload/{token} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\nContent-Type: multipart/form-data; boundary=probe\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )?;
        socket.write_all(&body)?;
        let mut response = String::new();
        socket.read_to_string(&mut response)?;
        Ok(response)
    };
    let response = upload()?;
    ensure!(response.contains("200 OK"), "{response}");
    let result: (bool, usize, String, String) =
        peer.wait_player_event(b"probe:reply\0", |_| true)?;
    assert_eq!(
        result,
        (
            false,
            22 + 21846 * 8,
            "data:image/png;base64,iVBORwD/".into(),
            "iVBORwD/".into()
        )
    );
    assert!(upload()?.contains("401 Unauthorized"));
    server.send("quit")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_database_exports_and_network_events_survive_resource_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nnode_executable = {node}\nlocal_oxmysql = true\n"
        ),
    )?;
    let owner = root.join("resources/framework");
    let consumer = root.join("resources/consumer");
    fs::create_dir_all(owner.join("lib/oxmysql"))?;
    fs::create_dir_all(&consumer)?;
    let manifest = "fx_version 'cerulean'\ngame 'gta5'\n";
    fs::write(
        owner.join("fxmanifest.lua"),
        format!("{manifest}server_scripts {{'helper.js','lib/oxmysql/build.js','server.lua'}}"),
    )?;
    fs::write(
        owner.join("lib/oxmysql/build.js"),
        r#"
        function require_promise() { return {createPool() {}}; }
        if (GetCurrentResourceName() !== 'framework') throw Error('driver owner');
        if (GetConvar('mysql_connection_string', '') !== 'mysql://127.0.0.1/local') throw Error('driver convar');
        for (const method of ['query', 'single', 'scalar', 'insert', 'update', 'prepare',
                              'rawExecute', 'transaction', 'execute', 'fetch']) {
            exports(method + '_async', async (query, params, caller) => {
                if (caller !== 'consumer' || query !== 'SELECT ?') throw Error('wrong caller');
                return params[0];
            });
        }
        exports('startTransaction', () => {});
        exports('awaitConnection', () => {});
        exports('isReady', () => true);
        "#,
    )?;
    fs::write(
        owner.join("helper.js"),
        r#"
        if (Object.keys(process.env).length || process.binding || process.getBuiltinModule) throw Error('unexpected driver access');
        const {Buffer} = require('node:buffer');
        if (Buffer !== global.Buffer || require('buffer').Buffer !== Buffer) throw Error('buffer aliases');
        exports('label', value => Buffer.from(value, 'hex').toString('utf8'));
        "#,
    )?;
    fs::write(
        owner.join("server.lua"),
        "exports('add', function(value) return value + 1 end)\nprint('FRAMEWORK_READY')",
    )?;
    fs::write(
        consumer.join("fxmanifest.lua"),
        format!("{manifest}server_script 'consumer.js'"),
    )?;
    fs::write(
        consumer.join("consumer.js"),
        r#"
        onNet('database:request', async (value, label) => {
            const player = Number(global.source);
            const result = exports.framework.add(value);
            const text = exports.framework.label(label);
            const answer = await exports.framework.scalar_async('SELECT ?', [result]);
            exports.framework.scalar('SELECT ?', [answer], row => {
                emitNet('database:reply', player, row, text);
            });
        });
        "#,
    )?;
    let mut server = Server::launch_with_env(
        root,
        &["server.toml", "+ensure", "framework", "+ensure", "consumer"],
        &[("FXSERVER_OXMYSQL_URL", "mysql://fixture@127.0.0.1/fixture")],
    )?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut peer = PlayerPeer::connect(tcp, udp, 424242)?;
    for value in [41, 42] {
        if value == 42 {
            server.send("restart framework")?;
            server.wait_for_count(root, "FRAMEWORK_READY", 2)?;
        }
        peer.send_event("database:request", (value, "c3a172"))?;
        let result: (i32, String) = peer.wait_player_event(b"database:reply\0", |_| true)?;
        assert_eq!(result, (value + 1, "ár".into()));
    }
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_exports_route_replies_to_two_ticketed_peers_after_refresh() -> Result<()> {
    let vectors: Value = serde_json::from_str(include_str!("fixtures/audit-ticket.json"))?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    let resources = toml::Value::String(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/node_network").into(),
    );
    fs::write(
        root.join("server.toml"),
        format!(
            "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nnode_executable = {node}\nresources_dir = {resources}\nstart_resources = ['js_provider', 'js_probe']\n[convars]\nsv_lan = 'false'\n"
        ),
    )?;
    let mut server = Server::launch_with_env(
        root,
        &["server.toml"],
        &[
            ("CFX_SERVER_ID", "fixture"),
            ("CFX_TICKET_PUBLIC_KEY", vectors["key"].as_str().unwrap()),
        ],
    )?;
    let log = server.wait_for(root, "UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut first = PlayerPeer::connect_with_ticket(tcp, udp, 42, vectors["linked"].as_str())?;
    first.claim_legacy_host()?;
    let mut second = PlayerPeer::connect_with_ticket(tcp, udp, 43, vectors["unlinked"].as_str())?;
    assert_ne!(first.id, second.id);
    let mut verify_replies = |sequence: i32| -> Result<()> {
        first.send_event("jsprobe:request", (sequence, "ár"))?;
        second.send_event("jsprobe:request", (sequence + 1, "víz"))?;
        for (peer, next, text) in [
            (&mut first, sequence + 1, "ár"),
            (&mut second, sequence + 2, "víz"),
        ] {
            let reply: (u16, i32, String, bool) =
                peer.wait_player_event(b"jsprobe:reply\0", |_| true)?;
            assert_eq!(reply, (peer.id, next, text.into(), true));
        }
        Ok(())
    };
    verify_replies(10)?;
    server.send("refresh")?;
    server.wait_for(root, "Refreshed resources.")?;
    server.send("restart js_provider")?;
    server.wait_for_count(root, "JSNET|provider-ready", 2)?;
    verify_replies(20)?;
    server.send("quit verification")?;
    assert!(server.exit()?.success());
    Ok(())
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
fn snapshots_peer_statistics_for_lua_over_an_admitted_enet_peer() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("resources/peer_stats_probe");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        include_str!("fixtures/peer-statistics/manifest.lua"),
    )?;
    fs::write(
        resource.join("server.lua"),
        include_str!("fixtures/peer-statistics/server.lua"),
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nstart_resources = ['peer_stats_probe']\n",
    )?;
    let mut server = Server::launch(root, &["server.toml"])?;
    let log = server.wait_for(root, "FxServer-Rust UDP discovery listening on ")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut player = PlayerPeer::connect(tcp, udp, 41626)?;
    service_peer_statistics(&mut player)?;
    let log = server.wait_for(root, "PEER-STATS|later_done|1|boolean|true")?;
    let stock = include_str!("fixtures/peer-statistics/stock.log");
    assert_eq!(
        verify_peer_statistics_records(&log)?,
        verify_peer_statistics_records(stock)?
    );
    server.send("quit")?;
    assert!(server.exit()?.success());
    Ok(())
}

fn peer_statistics_records(log: &str) -> BTreeMap<&str, &str> {
    log.lines()
        .filter_map(|line| line.strip_prefix("PEER-STATS|")?.split_once('|'))
        .collect()
}

fn verify_peer_statistics_records(log: &str) -> Result<BTreeMap<&str, &str>> {
    let mut records = peer_statistics_records(log);
    let mut epochs = Vec::new();
    for phase in ["first", "later"] {
        let mut sample = |field: &str| -> Result<i32> {
            let label = format!("{phase}_{field}");
            let value = records
                .remove(label.as_str())
                .with_context(|| format!("missing {label}"))?;
            let value = value
                .strip_prefix("1|integer|")
                .with_context(|| format!("expected one integer for {label}, got {value}"))?;
            Ok(value.parse()?)
        };
        let mut fields = [0; 8];
        for (index, field) in fields.iter_mut().enumerate() {
            *field = sample(&format!("named_{index}"))?;
            assert_eq!(*field, sample(&format!("hash_{index}"))?);
        }
        let loss_scale = rusty_enet::consts::PEER_PACKET_LOSS_SCALE as i32;
        assert!((0..=loss_scale).contains(&fields[0]));
        assert!((0..=loss_scale).contains(&fields[1]));
        assert!(fields[3] > 0 && fields[4] >= 0);
        assert!(fields[5] > 0 && fields[6] >= 0);
        assert!(fields[2] > 0 && fields[7] > 0);
        epochs.push((fields[2], fields[7]));
        for field in ["ping", "wrapped", "negative_wrap", "prefix", "source_nul"] {
            assert_eq!(sample(field)?, fields[3]);
        }
        for (field, index) in [("omitted", 0), ("float", 0), ("boolean", 1)] {
            assert_eq!(sample(field)?, fields[index]);
        }
        let label = format!("{phase}_raw_integer_zero");
        let raw_loss = records
            .remove(label.as_str())
            .with_context(|| format!("missing {label}"))?;
        if fields[0] == 0 {
            assert_eq!(raw_loss, "1|boolean|false");
        } else {
            assert_eq!(raw_loss, format!("1|integer|{}", fields[0]));
        }
    }
    assert!(epochs[1].0 - epochs[0].0 >= 10_000);
    assert!(epochs[1].1 - epochs[0].1 >= 1_000);
    Ok(records)
}

fn service_peer_statistics(player: &mut PlayerPeer) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        player.command_print()?;
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated FXServer instance with the peer statistics fixture"]
fn drives_peer_statistics_comparison_peer() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_PEER_STATS_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback(), "fixture is loopback-only");
    let mut player = PlayerPeer::connect(address, address, 41626)?;
    service_peer_statistics(&mut player)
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

#[tokio::test]
async fn posts_private_listing_heartbeat_with_the_public_status_snapshot() -> Result<()> {
    use axum::{Router, body::Bytes, http::HeaderMap, routing::post};

    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let receiver = listener.local_addr()?;
    let udp = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let udp_receiver = udp.local_addr()?;
    let (capture, mut requests) = tokio::sync::mpsc::channel(1);
    let route = post(move |headers: HeaderMap, body: Bytes| async move {
        let _ = capture.send((headers, body)).await;
        "{}"
    });
    let server =
        tokio::spawn(
            async move { axum::serve(listener, Router::new().route("/master", route)).await },
        );
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("probe.cfg"),
        format!(
            "endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\nset sv_master2 http://{receiver}/master\nset sv_master3 {udp_receiver}\nset sv_listingIpOverride 127.0.0.1\nset sv_listingHostOverride localhost.test\nset sv_forceIndirectListing true\nsv_hostname Diagnostics\n",
        ),
    )?;
    let mut child = Server::launch_with_env(
        root.path(),
        &["+exec", "probe.cfg"],
        &[("CFX_LISTING_TOKEN", "fixture-listing-token")],
    )?;
    let (headers, body) = tokio::time::timeout(TIMEOUT, requests.recv())
        .await?
        .context("listing receiver stopped")?;
    let payload: Value = serde_json::from_slice(&body)?;
    let startup = child.wait_for(root.path(), "FxServer-Rust UDP discovery listening")?;
    let address = addresses(&startup, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp_source = addresses(&startup, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut packet = [0; 128];
    let (length, from) = tokio::time::timeout(TIMEOUT, udp.recv_from(&mut packet)).await??;
    assert_eq!(from, udp_source);
    assert_eq!(&packet[..length], b"\xff\xff\xff\xffheartbeat DarkPlaces\n");
    assert_eq!(headers["content-type"], "application/json; charset=utf-8");
    assert_eq!(payload["port"], address.port());
    assert_eq!(payload["listingToken"], "fixture-listing-token");
    assert_eq!(payload["ipOverride"], "127.0.0.1");
    assert_eq!(payload["hostOverride"], "localhost.test");
    assert_eq!(payload["private"], true);
    assert_eq!(payload["forceIndirectListing"], true);
    for (field, route) in [
        ("info", "/info.json"),
        ("dynamic", "/dynamic.json"),
        ("players", "/players.json"),
    ] {
        let published = info(address, route, "")?;
        assert_eq!(payload["fallbackData"][field], published);
        assert!(!published.to_string().contains("fixture-listing-token"));
    }
    child.send("heartbeat")?;
    let (_, second) = tokio::time::timeout(TIMEOUT, requests.recv())
        .await?
        .context("manual heartbeat did not reach the HTTP receiver")?;
    assert_eq!(serde_json::from_slice::<Value>(&second)?, payload);
    let (length, from) = tokio::time::timeout(TIMEOUT, udp.recv_from(&mut packet)).await??;
    assert_eq!(from, udp_source);
    assert_eq!(&packet[..length], b"\xff\xff\xff\xffheartbeat DarkPlaces\n");
    child.send("quit")?;
    assert!(child.exit()?.success());
    server.abort();
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
#[path = "server_administration/active_load.rs"]
mod active_load;

#[cfg(windows)]
#[test]
#[ignore = "requires VMENU_SERVER, NODE_EXECUTABLE, FX_CLASSIC_REFERENCE and .NET Framework 4 csc"]
fn managed_vmenu_bridge_handshake() -> Result<()> {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir()?;
    let base = root.path();
    let resource = base.join("resources/vMenu.Enhanced");
    let server = resource.join("server");
    fs::create_dir_all(&server)?;
    let source = std::path::PathBuf::from(std::env::var("VMENU_SERVER")?).join("net_bridge.js");
    fs::copy(source, server.join("net_bridge.js"))?;
    let (sync, mode) = if let Some(dictionary) = std::env::var_os("FX_ONESYNC_DICTIONARY") {
        fs::copy(dictionary, base.join("dictionary.bin"))?;
        (
            "local_onesync = true\nlocal_onesync_big = true\nonesync_dictionary = 'dictionary.bin'\n",
            "yes",
        )
    } else {
        ("", "no")
    };
    fs::write(
        resource.join("fxmanifest.lua"),
        format!(
            "fx_version 'cerulean'\ngame 'gta5'\nnode_version '22'\nmanaged_sync '{mode}'\nserver_scripts {{'server/net_bridge.js', 'server/vMenu.Legacy.Core.Server.net.dll', 'local.lua'}}"
        ),
    )?;
    fs::write(
        resource.join("local.lua"),
        "AddEventHandler('managed:echo', function() print('MANAGED-LUA-LEAK') end)",
    )?;
    let compiler = std::path::PathBuf::from(std::env::var("SystemRoot")?)
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let core = base.join("CitizenFX.Core.Server.dll");
    let host = base.join("Host.exe");
    let dll = server.join("vMenu.Legacy.Core.Server.net.dll");
    let reference = std::path::PathBuf::from(std::env::var("FX_CLASSIC_REFERENCE")?);
    for (source, output, dependency) in [
        (r"tools\managed\Core.cs", &core, None),
        (r"tools\managed\Host.cs", &host, Some(&core)),
        (
            r"tests\fixtures\mono_events\MenuBridge.cs",
            &dll,
            Some(&reference),
        ),
    ] {
        let mut command = Command::new(&compiler);
        command
            .arg("/nologo")
            .arg(format!("/out:{}", output.display()));
        if output != &host {
            command.arg("/target:library");
        }
        if let Some(path) = dependency {
            command.arg(format!("/r:{}", path.display()));
        }
        ensure!(
            command.arg(source).status()?.success(),
            "compiling {source}"
        );
    }
    use std::fmt::Write as _;
    let mut hash = String::new();
    for byte in Sha256::digest(fs::read(dll)?) {
        write!(hash, "{byte:02x}")?;
    }
    let node = std::env::var("NODE_EXECUTABLE")?;
    fs::write(
        base.join("server.toml"),
        format!(
            r#"
bind = '127.0.0.1:0'
local_game = true
{sync}start_resources = ['vMenu.Enhanced']
node_executable = '{node}'
[node_module_sha256]
'vMenu.Enhanced' = '6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840'
[managed]
host = '{}'
[managed.assemblies]
'vMenu.Enhanced' = '{hash}'
"#,
            host.display()
        ),
    )?;
    let mut child = Server::launch(base, &["server.toml"])?;
    let log = child.wait_for(base, "MENU-HANDSHAKE-OK")?;
    let tcp = addresses(&log, "FxServer-Rust HTTP status listening on http://")?[0];
    let udp = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    let mut peer = PlayerPeer::connect(tcp, udp, 73)?;
    child.wait_for(base, &format!("MANAGED-JOIN {}", peer.id))?;
    peer.send_event("playerJoining", ("forged",))?;
    let world = http_json(
        tcp,
        "/vMenu.Enhanced/world?test=1",
        "",
        "X-Probe: fixture\r\n",
    )?;
    assert_eq!(world["world"], true);
    let response: (i32, bool, String) = peer.wait_player_event(b"managed:world\0", |_| true)?;
    assert_eq!(response, (42, true, "ready\0now".into()));
    for path in ["text", "binary"] {
        assert_eq!(info(tcp, &format!("/vMenu.Enhanced/{path}"), "a\0b")?, true);
    }
    let oversized = info(tcp, "/vMenu.Enhanced/text", &"a".repeat(50 * 1024)).unwrap_err();
    assert!(oversized.to_string().contains("413"), "{oversized}");
    let mut cancelled = TcpStream::connect_timeout(&tcp, TIMEOUT)?;
    cancelled.write_all(b"POST /vMenu.Enhanced/cancel HTTP/1.0\r\nContent-Length: 4\r\n\r\nx")?;
    child.wait_for(base, "MENU-CANCEL-WAIT")?;
    drop(cancelled);
    child.wait_for(base, "MENU-CANCEL-OK")?;
    peer.send_event("managed:fail", [0u8; 0])?;
    child.wait_for(
        base,
        "Managed network handler failed: InvalidOperationException",
    )?;
    peer.send_event("vMenu.Enhanced:NetBridge:HelloBack", ("untrusted",))?;
    let payload =
        serde_json::json!({"values": [42, true, "nested\0string", {"name": "echo"}, null, [], {}]});
    peer.send_event("managed:echo", ("net:65535", &payload))?;
    let (source, echo): (String, Value) = peer
        .wait_player_event(b"managed:echo:reply\0", |_| true)
        .with_context(|| fs::read_to_string(base.join("server.log")).unwrap_or_default())?;
    assert_eq!(source, peer.id.to_string());
    assert_eq!(echo, payload);
    peer.send_event("managed:source", ("net:65535",))?;
    let (source,): (String,) = peer.wait_player_event(b"managed:echo:source\0", |_| true)?;
    assert_eq!(source, format!("net:{}", peer.id));
    child.send("add_ace group.menu menu.probe allow")?;
    for (round, action) in ["add", "remove"].into_iter().enumerate() {
        child.send(&format!("{action}_principal player.{} group.menu", peer.id))?;
        child.send("menu_check ready")?;
        let log = child.wait_for_count(base, "MENU-HANDSHAKE-OK", round + 2)?;
        assert!(!log.contains("-LEAK"), "{log}");
        assert_eq!(log.matches("MANAGED-JOIN ").count(), 1, "{log}");
        peer.send_event("managed:acl", [0u8; 0])?;
        let response: (bool, bool, bool) = peer
            .wait_player_event(b"managed:permission\0", |_| true)
            .with_context(|| fs::read_to_string(base.join("server.log")).unwrap_or_default())?;
        assert_eq!(response, (round == 0, true, true));
    }
    child.send("restart vMenu.Enhanced")?;
    child.wait_for_count(base, "MENU-HANDSHAKE-OK", 4)?;
    assert_eq!(info(tcp, "/vMenu.Enhanced/text", "a\0b")?, true);
    peer.send_event("managed:source", [0u8; 0])?;
    let (source,): (String,) = peer.wait_player_event(b"managed:echo:source\0", |_| true)?;
    assert_eq!(source, format!("net:{}", peer.id));
    child.send("quit")?;
    assert!(child.exit()?.success());
    Ok(())
}

#[test]
#[cfg(windows)]
fn managed_server_identity_matches_lua() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let probe = dir.path().join("Identity.cs");
    let exe = dir.path().join("Identity.exe");
    fs::write(
        &probe,
        r#"using CitizenFX.Core.Native;
public static class Identity {
    public static int Main() {
        return API.IsDuplicityVersion() && API.GetGameBuildNumber() == 0 && API.GetGameName() == "fxserver" ? 0 : 1;
    }
}"#,
    )?;
    let csc = std::path::PathBuf::from(std::env::var("SystemRoot")?)
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    if !csc.is_file() {
        return Ok(());
    }
    ensure!(
        Command::new(csc)
            .arg("/nologo")
            .arg(format!("/out:{}", exe.display()))
            .arg(r"tools\managed\Core.cs")
            .arg(probe)
            .status()?
            .success()
    );
    ensure!(Command::new(exe).status()?.success());
    Ok(())
}
