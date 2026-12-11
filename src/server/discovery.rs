use std::{
    collections::HashMap,
    fmt::Write,
    net::IpAddr,
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use tokio::net::UdpSocket;

use crate::config::{StartupState, console_bool};

use super::sessions::Sessions;

const OOB_PREFIX: &[u8] = b"\xff\xff\xff\xff";
const GET_STATUS: &[u8] = b"getstatus";
const MAX_STATUS_BYTES: usize = 65_507 - OOB_PREFIX.len();
const STATUS_BURST: f64 = 5.0;
const MAX_STATUS_PEERS: usize = 256;

#[derive(Clone)]
pub(super) struct Discovery {
    status: Arc<RwLock<DiscoveryStatus>>,
    sessions: Option<Sessions>,
    status_limit: Arc<Mutex<HashMap<IpAddr, StatusQuota>>>,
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
            status_limit: Arc::default(),
        }
    }

    pub(super) fn with_sessions(mut self, sessions: Option<Sessions>) -> Self {
        self.sessions = sessions;
        self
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
            }
        }
    }

    pub(super) fn response(&self, packet: &[u8], peer: IpAddr) -> Option<Vec<u8>> {
        let peer = peer.to_canonical();
        if !peer.is_loopback() {
            return None;
        }
        let packet = packet.strip_prefix(OOB_PREFIX)?;
        let body = if let Some(suffix) = packet.strip_prefix(b"getinfo") {
            self.info_response(suffix)?
        } else if packet
            .get(..GET_STATUS.len())
            .is_some_and(|command| command.eq_ignore_ascii_case(GET_STATUS))
            && matches!(packet.get(GET_STATUS.len()), None | Some(b' ' | b'\n'))
        {
            self.status_response(peer)?
        } else {
            return None;
        };
        let mut response = Vec::with_capacity(OOB_PREFIX.len() + body.len());
        response.extend_from_slice(OOB_PREFIX);
        response.extend_from_slice(body.as_bytes());
        Some(response)
    }

    fn info_response(&self, suffix: &[u8]) -> Option<String> {
        let challenge = match suffix {
            [] => "",
            [b' ' | b'\n', challenge @ ..] if challenge.len() <= 8 => {
                let end = challenge
                    .iter()
                    .position(|&byte| matches!(byte, b' ' | b'\n'))
                    .unwrap_or(challenge.len());
                let challenge = &challenge[..end];
                if !challenge
                    .iter()
                    .all(|byte| byte.is_ascii_graphic() && *byte != b'\\')
                {
                    return None;
                }
                std::str::from_utf8(challenge).ok()?
            }
            _ => return None,
        };
        let status = self
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(format!(
            "infoResponse\n\\sv_maxclients\\{}\\clients\\{}\\challenge\\{challenge}\\gamename\\CitizenFX\\protocol\\4\\hostname\\{}\\gametype\\{}\\mapname\\{}\\iv\\{}",
            status.max_clients,
            self.sessions.as_ref().map_or(0, Sessions::connected_count),
            status.hostname,
            status.gametype,
            status.mapname,
            status.version,
        ))
    }

    fn status_response(&self, peer: IpAddr) -> Option<String> {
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
        let mut body = format!(
            "statusResponse\n\\sv_maxclients\\{}\\clients\\{count}\n",
            info_field(&status.max_clients)
        );
        for name in names {
            let name = info_field(&name).replace('"', "");
            if body.len() + name.len() + 7 > MAX_STATUS_BYTES {
                break;
            }
            let _ = writeln!(body, "0 0 \"{name}\"");
        }
        if body.len() + detail.server_info.len() <= MAX_STATUS_BYTES {
            body.push_str(&detail.server_info);
        }
        Some(body)
    }

    fn take_status_token(&self, peer: IpAddr, now: Instant) -> bool {
        let mut limits = self
            .status_limit
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if limits.len() >= MAX_STATUS_PEERS && !limits.contains_key(&peer) {
            limits.retain(|_, quota| now.duration_since(quota.updated) < Duration::from_secs(5));
            if limits.len() >= MAX_STATUS_PEERS {
                return false;
            }
        }
        let quota = limits.entry(peer).or_insert(StatusQuota {
            updated: now,
            available: STATUS_BURST,
        });
        quota.available =
            (quota.available + now.duration_since(quota.updated).as_secs_f64()).min(STATUS_BURST);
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
