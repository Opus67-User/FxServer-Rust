use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use crate::hash::rage_hash;

const JOIN_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECTED_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Clone)]
pub(super) struct Sessions {
    capacity: u16,
    entries: Arc<Mutex<Vec<Option<Session>>>>,
}

struct Session {
    ip: IpAddr,
    guid: u64,
    name: String,
    token: String,
    token_hash: u32,
    peer: Option<SocketAddr>,
    expires: Instant,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new(1)
    }
}

impl Sessions {
    pub(super) fn new(capacity: u16) -> Self {
        Self {
            capacity,
            entries: Arc::new(Mutex::new(
                std::iter::repeat_with(|| None)
                    .take(usize::from(capacity))
                    .collect(),
            )),
        }
    }

    pub(super) fn capacity(&self) -> u16 {
        self.capacity
    }

    pub(super) fn admit(
        &self,
        ip: IpAddr,
        guid: u64,
        name: String,
    ) -> Result<String, &'static str> {
        let ip = ip.to_canonical();
        if !ip.is_loopback() {
            return Err("Local game sessions are restricted to loopback.");
        }

        let mut entries = self.live_entries();
        let same_guid = entries.iter().enumerate().find_map(|(index, entry)| {
            let session = entry.as_ref()?;
            (session.guid == guid).then_some((index, session))
        });
        let index = if let Some((index, session)) = same_guid {
            if session.peer.is_some() || session.ip != ip {
                return Err("A client with this GUID already has a session.");
            }
            index
        } else {
            entries
                .iter()
                .position(Option::is_none)
                .ok_or("The local game server is full.")?
        };

        for _ in 0..8 {
            let token = generate_token().ok_or("Could not create a connection token.")?;
            let token_hash = rage_hash(token.bytes());
            if entries
                .iter()
                .flatten()
                .any(|entry| entry.token_hash == token_hash)
            {
                continue;
            }

            entries[index] = Some(Session {
                ip,
                guid,
                name,
                token: token.clone(),
                token_hash,
                peer: None,
                expires: Instant::now() + JOIN_TIMEOUT,
            });
            return Ok(token);
        }
        Err("Could not create a connection token.")
    }

    pub(super) fn authorizes_http(&self, ip: IpAddr, token: &str) -> bool {
        let ip = ip.to_canonical();
        self.live_entries()
            .iter()
            .flatten()
            .any(|session| session.ip == ip && session.token == token)
    }

    pub(super) fn allows_token_hash(&self, hash: u32, peer: SocketAddr) -> bool {
        let ip = peer.ip().to_canonical();
        let mut authorized = false;
        for session in self.live_entries().iter().flatten() {
            let matches = session.token_hash == hash && session.ip == ip;
            if session.peer == Some(peer) {
                return matches;
            }
            authorized |= matches && session.peer.is_none();
        }
        authorized
    }

    pub(super) fn connect(
        &self,
        peer: SocketAddr,
        guid: &str,
        token: &str,
    ) -> Option<(u16, String)> {
        let mut entries = self.live_entries();
        let (index, session) = match_session(&mut entries, peer, guid, token)?;
        session.peer = Some(peer);
        session.expires = Instant::now() + CONNECTED_TIMEOUT;
        Some((player_id(index), session.name.clone()))
    }

    pub(super) fn validate_pending(&self, peer: SocketAddr, guid: &str, token: &str) -> bool {
        let mut entries = self.live_entries();
        let Some((_, session)) = match_session(&mut entries, peer, guid, token) else {
            return false;
        };
        if session.peer.is_some() {
            return false;
        }
        session.expires = Instant::now() + JOIN_TIMEOUT;
        true
    }

    pub(super) fn cancel_pending(&self, peer: SocketAddr, guid: &str, token: &str) {
        let mut entries = self.live_entries();
        if let Some((index, session)) = match_session(&mut entries, peer, guid, token)
            && session.peer.is_none()
        {
            entries[index] = None;
        }
    }

    pub(super) fn disconnect(&self, peer: SocketAddr, id: u16) {
        let Some(index) = id.checked_sub(1).map(usize::from) else {
            return;
        };
        let mut entries = self.live_entries();
        if let Some(entry) = entries.get_mut(index)
            && entry
                .as_ref()
                .is_some_and(|session| session.peer == Some(peer))
        {
            *entry = None;
        }
    }

    pub(super) fn touch(&self, peer: SocketAddr, id: u16) -> bool {
        let Some(index) = id.checked_sub(1).map(usize::from) else {
            return false;
        };
        let mut entries = self.live_entries();
        let Some(session) = entries.get_mut(index).and_then(Option::as_mut) else {
            return false;
        };
        if session.peer != Some(peer) {
            return false;
        }

        session.expires = Instant::now() + CONNECTED_TIMEOUT;
        true
    }

    pub(super) fn connected_count(&self) -> usize {
        self.live_entries()
            .iter()
            .flatten()
            .filter(|session| session.peer.is_some())
            .count()
    }

    pub(super) fn connected_players(&self) -> Vec<(u16, String)> {
        self.live_entries()
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let session = entry.as_ref()?;
                session
                    .peer
                    .map(|_| (player_id(index), session.name.clone()))
            })
            .collect()
    }

    fn live_entries(&self) -> MutexGuard<'_, Vec<Option<Session>>> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        for entry in &mut *entries {
            if entry.as_ref().is_some_and(|session| session.expires <= now) {
                *entry = None;
            }
        }
        entries
    }
}

fn match_session<'a>(
    entries: &'a mut [Option<Session>],
    peer: SocketAddr,
    guid: &str,
    token: &str,
) -> Option<(usize, &'a mut Session)> {
    let guid = guid.parse::<u64>().ok()?;
    let ip = peer.ip().to_canonical();
    if entries
        .iter()
        .flatten()
        .any(|session| session.peer == Some(peer) && session.token != token)
    {
        return None;
    }
    entries
        .iter_mut()
        .enumerate()
        .filter_map(|(index, entry)| Some((index, entry.as_mut()?)))
        .find(|(_, session)| {
            session.token == token
                && session.guid == guid
                && session.ip == ip
                && session.peer.is_none_or(|bound| bound == peer)
        })
}

fn player_id(index: usize) -> u16 {
    u16::try_from(index + 1).expect("player index is below the configured u16 capacity")
}

fn generate_token() -> Option<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).ok()?;
    random[6] = (random[6] & 0x0f) | 0x40;
    random[8] = (random[8] & 0x3f) | 0x80;

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut token = String::with_capacity(36);
    for (index, byte) in random.into_iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            token.push('-');
        }
        token.push(char::from(HEX[usize::from(byte >> 4)]));
        token.push(char::from(HEX[usize::from(byte & 0xf)]));
    }
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn binds_token_to_guid_and_peer_until_disconnect() {
        let sessions = Sessions::default();
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let peer = SocketAddr::new(ip, 30121);
        let other_port = SocketAddr::new(ip, 30122);
        let remote_ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        assert!(sessions.admit(remote_ip, 42, "Remote".into()).is_err());
        let token = sessions.admit(ip, 42, "Local".into()).unwrap();
        assert_eq!(token.len(), 36);
        assert!(sessions.authorizes_http(ip, &token));
        assert!(!sessions.authorizes_http(remote_ip, &token));
        let hash = rage_hash(token.bytes());
        assert!(sessions.allows_token_hash(hash, peer));
        assert!(!sessions.allows_token_hash(hash, SocketAddr::new(remote_ip, 30121)));
        assert!(!sessions.validate_pending(peer, "41", &token));
        assert!(sessions.validate_pending(peer, "42", &token));
        assert_eq!(sessions.connected_count(), 0);
        assert_eq!(sessions.connect(peer, "41", &token), None);
        assert_eq!(
            sessions.connect(peer, "42", &token),
            Some((1, "Local".into()))
        );
        assert!(!sessions.allows_token_hash(hash, other_port));
        assert_eq!(sessions.connect(other_port, "42", &token), None);
        assert!(!sessions.touch(other_port, 1));
        assert!(sessions.touch(peer, 1));
        assert!(sessions.admit(ip, 42, "Local".into()).is_err());

        sessions.disconnect(peer, 1);
        assert!(!sessions.authorizes_http(ip, &token));
        assert!(sessions.admit(ip, 42, "Local".into()).is_ok());
    }

    #[test]
    fn assigns_distinct_slots_and_reuses_only_a_released_slot() {
        let sessions = Sessions::new(2);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let first = SocketAddr::new(ip, 30121);
        let second = SocketAddr::new(ip, 30122);
        let third = SocketAddr::new(ip, 30123);

        assert_eq!(sessions.capacity(), 2);
        let alpha = sessions.admit(ip, 101, "Alpha".into()).unwrap();
        let beta = sessions.admit(ip, 102, "Beta".into()).unwrap();
        assert_ne!(alpha, beta);
        assert!(sessions.admit(ip, 103, "Gamma".into()).is_err());
        assert_eq!(sessions.connected_count(), 0);

        assert_eq!(
            sessions.connect(second, "102", &beta),
            Some((2, "Beta".into()))
        );
        assert_eq!(
            sessions.connect(first, "101", &alpha),
            Some((1, "Alpha".into()))
        );
        assert!(sessions.admit(ip, 101, "Duplicate".into()).is_err());
        assert_eq!(
            sessions.connect(first, "101", &alpha),
            Some((1, "Alpha".into()))
        );
        assert_eq!(sessions.connect(first, "102", &beta), None);
        assert_eq!(
            sessions.connected_players(),
            vec![(1, "Alpha".into()), (2, "Beta".into())]
        );
        assert_eq!(sessions.connected_count(), 2);

        sessions.disconnect(first, 2);
        assert_eq!(sessions.connected_count(), 2);
        sessions.disconnect(first, 1);
        assert_eq!(sessions.connected_players(), vec![(2, "Beta".into())]);
        assert!(!sessions.authorizes_http(ip, &alpha));
        assert!(sessions.authorizes_http(ip, &beta));

        let gamma = sessions.admit(ip, 103, "Gamma".into()).unwrap();
        let hash = rage_hash(gamma.bytes());
        assert!(!sessions.allows_token_hash(hash, second));
        assert!(sessions.allows_token_hash(hash, third));
        assert_eq!(sessions.connect(second, "103", &gamma), None);
        assert_eq!(
            sessions.connect(third, "103", &gamma),
            Some((1, "Gamma".into()))
        );
        assert_eq!(
            sessions.connected_players(),
            vec![(1, "Gamma".into()), (2, "Beta".into())]
        );
    }

    #[test]
    fn rotates_pending_tokens_and_expires_unused_capacity() {
        let sessions = Sessions::new(2);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let other_ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
        let peer = SocketAddr::new(ip, 30121);

        let pending = sessions.admit(ip, 101, "Pending".into()).unwrap();
        assert!(
            sessions
                .admit(other_ip, 101, "Different IP".into())
                .is_err()
        );
        let replacement = sessions.admit(ip, 101, "Replacement".into()).unwrap();
        assert!(!sessions.authorizes_http(ip, &pending));
        assert!(!sessions.allows_token_hash(rage_hash(pending.bytes()), peer));
        assert!(sessions.authorizes_http(ip, &replacement));

        let expired = sessions.admit(ip, 102, "Expires".into()).unwrap();
        {
            let mut entries = sessions.live_entries();
            entries[1].as_mut().unwrap().expires = Instant::now();
        }

        assert!(!sessions.authorizes_http(ip, &expired));
        assert!(sessions.admit(ip, 103, "New".into()).is_ok());
        assert_eq!(
            sessions.connect(peer, "101", &replacement),
            Some((1, "Replacement".into()))
        );
        {
            let mut entries = sessions.live_entries();
            entries[0].as_mut().unwrap().expires = Instant::now();
        }
        assert!(!sessions.touch(peer, 1));
        assert!(sessions.connected_players().is_empty());
    }
}
