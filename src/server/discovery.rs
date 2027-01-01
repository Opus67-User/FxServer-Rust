use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, RwLock},
    time::Instant,
};

use anyhow::{Context, Result};
use tokio::net::UdpSocket;

use crate::config::{SharedStartupState, StartupState, console_bool};
use crate::scripting::CommandRequest;

use super::{event_limits::Limit, sessions::Sessions};

const OOB_PREFIX: &[u8] = b"\xff\xff\xff\xff";
const GET_STATUS: &[u8] = b"getstatus";
const MAX_STATUS_BYTES: usize = 65_507 - OOB_PREFIX.len();
const INFO: Limit = Limit {
    rate: 2.0,
    burst: 10.0,
};
const STATUS: Limit = Limit {
    rate: 1.0,
    burst: 5.0,
};
const RCON: Limit = Limit {
    rate: 0.2,
    burst: 5.0,
};
const MAX_STATUS_PEERS: usize = 256;

#[derive(Clone)]
pub(super) struct Discovery {
    status: Arc<RwLock<DiscoveryStatus>>,
    sessions: Option<Sessions>,
    info_limit: Arc<Mutex<HashMap<IpAddr, StatusQuota>>>,
    status_limit: Arc<Mutex<HashMap<IpAddr, StatusQuota>>>,
    console: Option<Arc<RemoteConsole>>,
}

struct RemoteConsole {
    state: SharedStartupState,
    commands: tokio::sync::mpsc::Sender<CommandRequest>,
    limits: Mutex<HashMap<IpAddr, StatusQuota>>,
}

#[derive(Clone)]
struct DiscoveryStatus {
    hostname: String,
    gametype: String,
    mapname: String,
    max_clients: String,
    version: i32,
    detailed: Option<DetailedStatus>,
}

#[derive(Clone)]
struct DetailedStatus {
    show_players: bool,
    server_info: String,
}

struct StatusQuota {
    updated: Instant,
    available: f64,
}

impl Discovery {
    pub(super) fn new(
        hostname: &str,
        gametype: &str,
        mapname: &str,
        max_clients: String,
        version: i32,
    ) -> Self {
        Self {
            status: Arc::new(RwLock::new(DiscoveryStatus {
                hostname: info_field(hostname),
                gametype: info_field(gametype),
                mapname: info_field(mapname),
                max_clients,
                version,
                detailed: None,
            })),
            sessions: None,
            info_limit: Arc::default(),
            status_limit: Arc::default(),
            console: None,
        }
    }

    pub(super) fn with_sessions(mut self, sessions: Option<Sessions>) -> Self {
        self.sessions = sessions;
        self
    }

    pub(super) fn with_console(
        mut self,
        commands: tokio::sync::mpsc::Sender<CommandRequest>,
        state: SharedStartupState,
    ) -> Self {
        self.console = Some(Arc::new(RemoteConsole {
            commands,
            state,
            limits: Mutex::default(),
        }));
        self
    }

    pub(super) fn handle_rcon(&self, packet: &[u8], peer: SocketAddr, sockets: &Arc<[UdpSocket]>) {
        let address = peer.ip().to_canonical();
        let Some(console) = &self.console else { return };
        let remote = || {
            StartupState::read(&console.state)
                .convar(b"sv_remotercon")
                .is_some_and(|value| console_bool(&String::from_utf8_lossy(value)))
        };
        if packet.len() > 4096 || !(address.is_loopback() || remote()) {
            return;
        }
        let Some(data) = packet.strip_prefix(OOB_PREFIX) else {
            return;
        };
        if !data
            .get(..4)
            .is_some_and(|name| name.eq_ignore_ascii_case(b"rcon"))
            || !matches!(data.get(4), Some(b' ' | b'\n'))
        {
            return;
        }
        let Ok(line) = std::str::from_utf8(&data[5..]) else {
            return;
        };
        let Some((password, command)) = line.split_once([' ', '\n']) else {
            return;
        };
        if password.is_empty() || command.is_empty() || line.contains('\0') {
            return;
        }
        let limit = RCON.with_convars(
            &StartupState::read(&console.state),
            b"ratelimiter_rcon_rate",
            b"ratelimiter_rcon_burst",
        );
        if !Self::take_token(&console.limits, address, Instant::now(), limit) {
            return;
        }
        let sockets = Arc::clone(sockets);
        let reply = move |text: String| {
            let mut response = b"\xff\xff\xff\xffprint ".to_vec();
            let limit = text.floor_char_boundary(65_507 - response.len());
            response.extend_from_slice(&text.as_bytes()[..limit]);
            tokio::spawn(async move {
                for socket in sockets.iter() {
                    let _ = socket.send_to(&response, peer).await;
                }
            });
        };
        let configured = StartupState::read(&console.state).rcon_password;
        if !configured.enabled() {
            reply("The server must set rcon_password to be able to use this command.\n".into());
        } else if !configured.matches(password) {
            reply("Invalid password.\n".into());
        } else {
            console
                .limits
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&address);
            let _ = console
                .commands
                .try_send(CommandRequest::Rcon(command.to_owned(), Box::new(reply)));
        }
    }

    pub(super) fn with_getstatus(self, state: &StartupState) -> Self {
        let detail = console_bool(&state.text_convar("sv_enableGetStatus")).then(|| {
            let show_players = state
                .convar(b"sv_returnClientsListInGetStatus")
                .is_none_or(|value| console_bool(&String::from_utf8_lossy(value)));
            let mut server_info = String::new();
            for (name, value) in state.server_info() {
                let pair = format!("\\{}\\{}", info_field(&name), info_field(&value));
                if server_info.len() + pair.len() > MAX_STATUS_BYTES {
                    break;
                }
                server_info.push_str(&pair);
            }
            DetailedStatus {
                show_players,
                server_info,
            }
        });
        self.status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .detailed = detail;
        self
    }

    pub(super) fn replace_status(&self, updated: &Self) {
        let updated = updated
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        *self
            .status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = updated;
    }

    pub(super) async fn serve(self, sockets: Arc<[UdpSocket]>, endpoint: usize) -> Result<()> {
        let socket = &sockets[endpoint];
        let mut packet = vec![0; 65_536];
        loop {
            let (len, peer) = match socket.recv_from(&mut packet).await {
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                result => result.context("UDP discovery receive failed")?,
            };
            if let Some(response) = self.response(&packet[..len], peer.ip()) {
                for socket in sockets.iter() {
                    let _ = socket.send_to(&response, peer).await;
                }
            } else {
                self.handle_rcon(&packet[..len], peer, &sockets);
            }
        }
    }

    pub(super) fn response(&self, packet: &[u8], peer: IpAddr) -> Option<Vec<u8>> {
        let peer = peer.to_canonical();
        if !peer.is_loopback()
            && !self
                .sessions
                .as_ref()
                .is_some_and(|sessions| sessions.allows_peer(peer))
        {
            return None;
        }
        let packet = packet.strip_prefix(OOB_PREFIX)?;
        if let Some(suffix) = packet.strip_prefix(b"getinfo") {
            if !peer.is_loopback() && !self.take_info_token(peer, Instant::now()) {
                return None;
            }
            self.info_response(suffix)
        } else if packet
            .get(..GET_STATUS.len())
            .is_some_and(|command| command.eq_ignore_ascii_case(GET_STATUS))
            && matches!(packet.get(GET_STATUS.len()), None | Some(b' ' | b'\n'))
        {
            self.status_response(peer)
        } else {
            None
        }
    }

    fn response_buffer(capacity: usize) -> Vec<u8> {
        let mut response = Vec::with_capacity(OOB_PREFIX.len() + capacity);
        response.extend_from_slice(OOB_PREFIX);
        response
    }

    fn info_response(&self, suffix: &[u8]) -> Option<Vec<u8>> {
        let challenge = match suffix {
            [] => &[][..],
            [b' ' | b'\n', challenge @ ..] if challenge.len() <= 8 => {
                let end = challenge
                    .iter()
                    .position(|&byte| matches!(byte, b' ' | b'\n'))
                    .unwrap_or(challenge.len());
                &challenge[..end]
            }
            _ => return None,
        };
        let status = self
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut response = Self::response_buffer(
            144 + status.max_clients.len()
                + status.hostname.len()
                + status.gametype.len()
                + status.mapname.len(),
        );
        write!(
            response,
            "infoResponse\n\\sv_maxclients\\{}\\clients\\{}\\challenge\\",
            status.max_clients,
            self.sessions.as_ref().map_or(0, Sessions::connected_count),
        )
        .ok()?;
        response.extend_from_slice(challenge);
        write!(
            response,
            "\\gamename\\CitizenFX\\protocol\\4\\hostname\\{}\\gametype\\{}\\mapname\\{}\\iv\\{}",
            status.hostname, status.gametype, status.mapname, status.version,
        )
        .ok()?;
        Some(response)
    }

    fn status_response(&self, peer: IpAddr) -> Option<Vec<u8>> {
        let status = self
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let detail = status.detailed.as_ref()?;
        if !self.take_status_token(peer, Instant::now()) {
            return None;
        }
        let (count, names) = self.sessions.as_ref().map_or_else(
            || (0, Vec::new()),
            |sessions| sessions.discovery_players(detail.show_players),
        );
        let mut response = Self::response_buffer(
            (64 + status.max_clients.len()
                + detail.server_info.len()
                + names.iter().map(|name| name.len() + 7).sum::<usize>())
            .min(MAX_STATUS_BYTES),
        );
        write!(
            response,
            "statusResponse\n\\sv_maxclients\\{}\\clients\\{count}\n",
            info_field(&status.max_clients)
        )
        .ok()?;
        for name in names {
            let mut name = info_field(&name);
            name.retain(|character| character != '"');
            if response.len() + name.len() + 7 > OOB_PREFIX.len() + MAX_STATUS_BYTES {
                break;
            }
            writeln!(response, "0 0 \"{name}\"").ok()?;
        }
        if response.len() + detail.server_info.len() <= OOB_PREFIX.len() + MAX_STATUS_BYTES {
            response.extend_from_slice(detail.server_info.as_bytes());
        }
        Some(response)
    }

    fn take_status_token(&self, peer: IpAddr, now: Instant) -> bool {
        let (proxy, limit) = self.live_limit(
            peer,
            STATUS,
            b"ratelimiter_getstatus_rate",
            b"ratelimiter_getstatus_burst",
        );
        proxy || Self::take_token(&self.status_limit, peer, now, limit)
    }

    fn take_info_token(&self, peer: IpAddr, now: Instant) -> bool {
        let (proxy, limit) = self.live_limit(
            peer,
            INFO,
            b"ratelimiter_getinfo_rate",
            b"ratelimiter_getinfo_burst",
        );
        proxy || Self::take_token(&self.info_limit, peer, now, limit)
    }

    fn live_limit(&self, peer: IpAddr, limit: Limit, rate: &[u8], burst: &[u8]) -> (bool, Limit) {
        self.console.as_ref().map_or((false, limit), |console| {
            let state = StartupState::read(&console.state);
            (
                state.is_status_proxy(peer),
                limit.with_convars(&state, rate, burst),
            )
        })
    }

    fn take_token(
        limits: &Mutex<HashMap<IpAddr, StatusQuota>>,
        peer: IpAddr,
        now: Instant,
        limit: Limit,
    ) -> bool {
        let mut limits = limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if limits.len() >= MAX_STATUS_PEERS && !limits.contains_key(&peer) {
            limits.retain(|_, quota| {
                now.duration_since(quota.updated).as_secs_f64() * limit.rate < limit.burst
            });
            if limits.len() >= MAX_STATUS_PEERS {
                return false;
            }
        }
        let quota = limits.entry(peer).or_insert(StatusQuota {
            updated: now,
            available: limit.burst,
        });
        quota.available = (quota.available
            + now.duration_since(quota.updated).as_secs_f64() * limit.rate)
            .min(limit.burst);
        quota.updated = quota.updated.max(now);
        if quota.available < 1.0 {
            return false;
        }
        quota.available -= 1.0;
        true
    }
}

fn info_field(value: &str) -> String {
    value
        .chars()
        .filter(|&character| character != '\\' && !character.is_control())
        .take(128)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn other_computers_reach_the_console_only_when_the_server_allows_it() -> Result<()> {
        let config = crate::config::ServerConfig::default();
        let state = StartupState::new(&config);
        StartupState::write(&state).rcon_password = crate::config::PlayersToken::new("secret");
        let (commands, mut received) = tokio::sync::mpsc::channel(4);
        let discovery = Discovery::new("Server", "game", "map", "32".into(), 1)
            .with_console(commands, state.clone());
        let sockets: Arc<[UdpSocket]> = Arc::from([UdpSocket::bind("127.0.0.1:0").await?]);
        let mut send = |peer: &str, password: &str| {
            let packet = format!("rcon {password} status");
            let packet = [OOB_PREFIX, packet.as_bytes()].concat();
            discovery.handle_rcon(&packet, peer.parse().unwrap(), &sockets);
            received.try_recv().is_ok()
        };
        assert!(send("127.0.0.1:5000", "secret"));
        assert!(!send("192.0.2.1:5000", "secret"));
        StartupState::write(&state).set_convar(b"sv_remoteRcon", b"true");
        assert!(send("192.0.2.1:5000", "secret"));
        assert!(!send("192.0.2.1:5000", "wrong"));
        Ok(())
    }

    #[test]
    fn discovery_preserves_wire_bytes_and_status_payload_limit() {
        let discovery = Discovery::new("Server", "game", "map", "32".into(), 123);
        let peer = "127.0.0.1".parse().unwrap();
        assert_eq!(
            discovery.response(b"\xff\xff\xff\xffgetinfo 12345678", peer).unwrap(),
            b"\xff\xff\xff\xffinfoResponse\n\\sv_maxclients\\32\\clients\\0\\challenge\\12345678\\gamename\\CitizenFX\\protocol\\4\\hostname\\Server\\gametype\\game\\mapname\\map\\iv\\123"
        );
        for (request, challenge) in [
            (&b"\xff\xff\xff\xffgetinfo 123456\r\n"[..], &b"123456\r"[..]),
            (b"\xff\xff\xff\xffgetinfo 1234567\n", b"1234567"),
            (b"\xff\xff\xff\xffgetinfo a\\\xffb c", b"a\\\xffb"),
        ] {
            let response = discovery.response(request, peer).unwrap();
            let mut expected = b"\\challenge\\".to_vec();
            expected.extend_from_slice(challenge);
            expected.extend_from_slice(b"\\gamename\\");
            assert!(
                response
                    .windows(expected.len())
                    .any(|part| part == expected)
            );
        }
        for request in [
            &b"\xff\xff\xff\xffgetinfo 12345678\n"[..],
            b"\xff\xff\xff\xffgetinfo 12345678\r\n",
        ] {
            assert!(discovery.response(request, peer).is_none());
        }
        let header = b"\xff\xff\xff\xffstatusResponse\n\\sv_maxclients\\32\\clients\\0\n";
        let remaining = 65_507 - header.len();
        for size in [remaining, remaining + 1] {
            discovery.status.write().unwrap().detailed = Some(DetailedStatus {
                show_players: true,
                server_info: "x".repeat(size),
            });
            let mut expected = header.to_vec();
            if size == remaining {
                expected.resize(65_507, b'x');
            }
            assert_eq!(
                discovery
                    .response(b"\xff\xff\xff\xffgetstatus", peer)
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn online_discovery_limits_remote_info_requests() {
        let discovery = Discovery::new("Server", "", "", "2".into(), 1);
        let peer = "192.0.2.1".parse().unwrap();
        let packet = b"\xff\xff\xff\xffgetinfo probe";
        assert!(discovery.response(packet, peer).is_none());
        let online = discovery.with_sessions(Some(Sessions::default().with_online(true)));
        for _ in 0..10 {
            assert!(online.response(packet, peer).is_some());
        }
        assert!(online.response(packet, peer).is_none());
    }

    #[test]
    fn limits_udp_status_burst_by_peer_and_refills() {
        let discovery = Discovery::new("Server", "", "", "2".into(), 1);
        let first = "127.0.0.1".parse().unwrap();
        let second = "127.0.0.2".parse().unwrap();
        let now = Instant::now();
        for _ in 0..5 {
            assert!(discovery.take_status_token(first, now));
        }
        assert!(!discovery.take_status_token(first, now));
        assert!(discovery.take_status_token(second, now));
        assert!(!discovery.take_status_token(first, now + Duration::from_millis(999)));
        assert!(discovery.take_status_token(first, now + Duration::from_secs(2)));
    }
}
