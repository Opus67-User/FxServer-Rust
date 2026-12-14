use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use tokio::net::UdpSocket;

use super::{
    Lease, MAX_BANDWIDTH, Voice,
    crypt::Crypt,
    protocol::{CRYPT_SETUP, CryptSetup, Packet, encode},
};

const MAX_DATAGRAM: usize = 1024;
const UDP_TIMEOUT: Duration = Duration::from_secs(5);

struct Route {
    sockets: Weak<[UdpSocket]>,
    endpoint: usize,
    remote: SocketAddr,
    last_received: Instant,
}

pub(super) struct Media {
    ip: IpAddr,
    crypt: Crypt,
    route: Option<Route>,
    received: u32,
    last_resync: Option<Instant>,
    window: Instant,
    audio_bytes: usize,
}

impl Media {
    pub(super) fn new(ip: IpAddr, [key, client, server]: [[u8; 16]; 3]) -> Self {
        Self {
            ip: ip.to_canonical(),
            crypt: Crypt::new(key, server, client),
            route: None,
            received: 0,
            last_resync: None,
            window: Instant::now(),
            audio_bytes: 0,
        }
    }

    pub(super) fn allow_audio(&mut self, len: usize) -> bool {
        if self.window.elapsed() >= Duration::from_secs(1) {
            self.audio_bytes = 0;
            self.window = Instant::now();
        }
        self.audio_bytes = self.audio_bytes.saturating_add(len);
        self.audio_bytes <= (MAX_BANDWIDTH / 8) as usize
    }

    pub(super) fn take_route(&mut self) -> Option<SocketAddr> {
        self.route.take().map(|route| route.remote)
    }

    #[cfg(test)]
    pub(super) fn expire_route(&mut self) {
        self.route.as_mut().unwrap().last_received -= UDP_TIMEOUT;
    }

    fn send(&mut self, payload: &[u8]) -> bool {
        let Some(route) = &self.route else {
            return false;
        };
        if route.last_received.elapsed() > UDP_TIMEOUT || payload.len() + 4 > MAX_DATAGRAM {
            return false;
        }
        let Some(sockets) = route.sockets.upgrade() else {
            return false;
        };
        let encrypted = self.crypt.seal(payload);
        sockets[route.endpoint]
            .try_send_to(&encrypted, route.remote)
            .is_ok()
    }
}

impl Voice {
    pub(in crate::server) fn datagram(
        &self,
        sockets: &Arc<[UdpSocket]>,
        endpoint: usize,
        remote: SocketAddr,
        packet: &[u8],
    ) -> bool {
        let ip = remote.ip().to_canonical();
        if !ip.is_loopback() || !(5..=MAX_DATAGRAM).contains(&packet.len()) {
            return false;
        }
        let mut state = self.state();
        let bound = state.udp_routes.get(&remote).copied();
        let candidates = bound.map_or(u16::MIN..=u16::MAX, |id| id..=id);
        for (&player, member) in state.players.range_mut(candidates) {
            let media = &mut member.media;
            if media.ip != ip || member.identity.id().is_none() {
                continue;
            }
            if bound.is_none()
                && media
                    .route
                    .as_ref()
                    .is_some_and(|route| route.last_received.elapsed() <= UDP_TIMEOUT)
            {
                continue;
            }
            let Some(payload) = media.crypt.open(packet) else {
                if bound.is_some() {
                    let idle = media
                        .route
                        .as_ref()
                        .is_some_and(|route| route.last_received.elapsed() > UDP_TIMEOUT);
                    if idle
                        && media
                            .last_resync
                            .is_none_or(|last| last.elapsed() > UDP_TIMEOUT)
                    {
                        media.last_resync = Some(Instant::now());
                        let _ = member
                            .outgoing
                            .try_send(encode(CRYPT_SETUP, CryptSetup::default()));
                    }
                    return true;
                }
                continue;
            };
            let previous = media.route.replace(Route {
                sockets: Arc::downgrade(sockets),
                endpoint,
                remote,
                last_received: Instant::now(),
            });
            media.received = media.received.saturating_add(1);
            let session = member.session;
            let audio = match payload[0] >> 5 {
                1 => {
                    media.send(&payload);
                    false
                }
                4 => media.allow_audio(payload.len()),
                _ => false,
            };
            if bound.is_none() {
                if let Some(previous) = previous {
                    state.udp_routes.remove(&previous.remote);
                }
                state.udp_routes.insert(remote, player);
            }
            if audio {
                state.audio(player, session, &payload);
            }
            return true;
        }
        false
    }
}

impl Lease {
    fn with_media<T>(&self, action: impl FnOnce(&mut Media) -> T) -> Option<T> {
        let mut state = self.voice.state();
        let member = state.players.get_mut(&self.player)?;
        if member.session != self.session || member.identity.id().is_none() {
            return None;
        }
        Some(action(&mut member.media))
    }

    pub(super) fn received_udp(&self) -> u32 {
        self.with_media(|media| media.received).unwrap_or_default()
    }

    pub(super) fn send_udp(&self, payload: &[u8]) -> bool {
        self.with_media(|media| media.send(payload))
            .unwrap_or(false)
    }

    pub(super) fn resync(&self, setup: CryptSetup) -> Option<Packet> {
        self.with_media(|media| {
            if setup.client_nonce.is_empty() {
                return Some(encode(
                    CRYPT_SETUP,
                    CryptSetup {
                        server_nonce: media.crypt.send_nonce().to_vec(),
                        ..Default::default()
                    },
                ));
            }
            if let Ok(nonce) = setup.client_nonce.try_into() {
                media.crypt.set_receive_nonce(nonce);
            }
            None
        })?
    }
}
