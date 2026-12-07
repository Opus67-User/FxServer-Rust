use std::{
    net::IpAddr,
    sync::{Arc, RwLock},
};

use anyhow::{Context, Result};
use tokio::net::UdpSocket;

use super::sessions::Sessions;

const PREFIX: &[u8] = b"\xff\xff\xff\xffgetinfo";

#[derive(Clone)]
pub(super) struct Discovery {
    status: Arc<RwLock<DiscoveryStatus>>,
    sessions: Option<Sessions>,
}

#[derive(Clone)]
struct DiscoveryStatus {
    hostname: String,
    gametype: String,
    mapname: String,
    max_clients: String,
    version: i32,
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
            })),
            sessions: None,
        }
    }

    pub(super) fn with_sessions(mut self, sessions: Option<Sessions>) -> Self {
        self.sessions = sessions;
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
            if !matches!(peer.ip(), IpAddr::V4(ip) if ip.is_loopback())
                && !matches!(peer.ip(), IpAddr::V6(ip) if ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|mapped| mapped.is_loopback()))
            {
                continue;
            }
            if let Some(response) = self.response(&packet[..len]) {
                for socket in sockets.iter() {
                    let _ = socket.send_to(&response, peer).await;
                }
            }
        }
    }

    pub(super) fn response(&self, packet: &[u8]) -> Option<Vec<u8>> {
        let suffix = packet.strip_prefix(PREFIX)?;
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
        let body = format!(
            "infoResponse\n\\sv_maxclients\\{}\\clients\\{}\\challenge\\{challenge}\\gamename\\CitizenFX\\protocol\\4\\hostname\\{}\\gametype\\{}\\mapname\\{}\\iv\\{}",
            status.max_clients,
            self.sessions.as_ref().map_or(0, Sessions::connected_count),
            status.hostname,
            status.gametype,
            status.mapname,
            status.version,
        );
        let mut packet = vec![0xff; 4];
        packet.extend_from_slice(body.as_bytes());
        Some(packet)
    }
}

fn info_field(value: &str) -> String {
    value
        .chars()
        .filter(|&character| character != '\\' && !character.is_control())
        .take(128)
        .collect()
}
