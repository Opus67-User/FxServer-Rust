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
const BYTES_PER_SECOND: u64 = MAX_BANDWIDTH as u64 / 8;
const PACKET_OVERHEAD: u64 = 32;

struct Route {
    sockets: Weak<[UdpSocket]>,
    endpoint: usize,
    remote: SocketAddr,
    last_received: Instant,
}

pub(super) struct Media {
    pub(super) ip: IpAddr,
    crypt: Crypt,
    route: Option<Route>,
    received: u32,
    last_resync: Option<Instant>,
    refilled: Instant,
    available: u64,
}

impl Media {
    pub(super) fn new(ip: IpAddr, [key, client, server]: [[u8; 16]; 3]) -> Self {
        Self {
            ip: ip.to_canonical(),
            crypt: Crypt::new(key, server, client),
            route: None,
            received: 0,
            last_resync: None,
            refilled: Instant::now(),
            available: BYTES_PER_SECOND,
        }
    }

    pub(super) fn allow_audio(&mut self, len: usize) -> bool {
        let refills = self.refilled.elapsed().as_secs();
        if refills > 0 {
            self.refilled += Duration::from_secs(refills);
            self.available = refills
                .saturating_mul(BYTES_PER_SECOND)
                .saturating_add(self.available)
                .min(BYTES_PER_SECOND + BYTES_PER_SECOND / 4);
        }
        let cost = PACKET_OVERHEAD + len as u64;
        let allowed = cost <= self.available;
        if allowed {
            self.available -= cost;
        }
        allowed
    }

    pub(super) fn take_route(&mut self) -> Option<SocketAddr> {
        self.route.take().map(|route| route.remote)
    }

    fn active_route(&self) -> bool {
        self.route
            .as_ref()
            .is_some_and(|route| route.last_received.elapsed() <= UDP_TIMEOUT)
    }

    #[cfg(test)]
    pub(super) fn expire_route(&mut self) {
        self.route.as_mut().unwrap().last_received -= UDP_TIMEOUT;
    }

    fn seal(&mut self, payload: &[u8]) -> Option<Datagram> {
        let route = self.route.as_ref()?;
        if route.last_received.elapsed() > UDP_TIMEOUT || payload.len() + 4 > MAX_DATAGRAM {
            return None;
        }
        Some(Datagram {
            sockets: route.sockets.upgrade()?,
            endpoint: route.endpoint,
            remote: route.remote,
            encrypted: self.crypt.seal(payload),
        })
    }
}

struct Datagram {
    sockets: Arc<[UdpSocket]>,
    endpoint: usize,
    remote: SocketAddr,
    encrypted: Vec<u8>,
}

impl Datagram {
    fn send(&self) -> bool {
        self.sockets[self.endpoint]
            .try_send_to(&self.encrypted, self.remote)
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
        if !(5..=MAX_DATAGRAM).contains(&packet.len()) {
            return false;
        }
        let mut state = self.state();
        let bound = state.udp_routes.get(&remote).copied();
        let active = bound.filter(|id| state.players[id].media.active_route());
        let candidates: Vec<_> = match active {
            Some(id) => vec![id],
            None => state
                .addresses
                .range((ip, u32::MIN)..=(ip, u32::MAX))
                .map(|&(_, player)| player)
                .collect(),
        };
        for player in candidates {
            let Some(member) = state.players.get_mut(&player) else {
                continue;
            };
            let media = &mut member.media;
            if media.ip != ip || !member.identity.active() {
                continue;
            }
            if active.is_none() && media.active_route() {
                continue;
            }
            let Some(payload) = media.crypt.open(packet) else {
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
                    if let Some(reply) = media.seal(&payload) {
                        reply.send();
                    }
                    false
                }
                4 => media.allow_audio(payload.len()),
                _ => false,
            };
            if bound != Some(player) {
                if let Some(old) = bound {
                    state.players.get_mut(&old).unwrap().media.take_route();
                }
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
        if active.is_none()
            && let Some(member) = bound.and_then(|id| state.players.get_mut(&id))
            && member.identity.active()
            && member
                .media
                .last_resync
                .is_none_or(|last| last.elapsed() > UDP_TIMEOUT)
        {
            member.media.last_resync = Some(Instant::now());
            let _ = member
                .outgoing
                .try_send((encode(CRYPT_SETUP, CryptSetup::default()), None));
        }
        bound.is_some()
    }
}

impl Lease {
    fn with_media<T>(&self, action: impl FnOnce(&mut Media) -> T) -> Option<T> {
        let mut state = self.voice.state();
        let member = state.players.get_mut(&self.player)?;
        if member.session != self.session || !member.identity.active() {
            return None;
        }
        Some(action(&mut member.media))
    }

    pub(super) fn received_udp(&self) -> u32 {
        self.with_media(|media| media.received).unwrap_or_default()
    }

    pub(super) fn send_udp(&self, payload: &[u8]) -> bool {
        self.with_media(|media| media.seal(payload))
            .flatten()
            .is_some_and(|datagram| datagram.send())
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

#[test]
fn audio_budget_charges_overhead_and_carries_a_quarter_second() {
    let mut media = Media::new(IpAddr::from([127, 0, 0, 1]), [[0; 16]; 3]);
    let accepted = |media: &mut Media| (0..1000).take_while(|_| media.allow_audio(168)).count();
    assert_eq!(accepted(&mut media), 90);
    media.refilled -= Duration::from_secs(1);
    assert_eq!(accepted(&mut media), 90);
    media.refilled -= Duration::from_secs(10);
    assert_eq!(accepted(&mut media), 112);
    assert!(!media.allow_audio(69));
    assert!(media.allow_audio(68));
    assert!(!media.allow_audio(0));
}
