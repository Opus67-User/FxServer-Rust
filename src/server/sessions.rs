use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use crate::hash::rage_hash;

const JOIN_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECTED_TIMEOUT: Duration = Duration::from_secs(45);
const LOCAL_PLAYER_ID: u16 = 1;

#[derive(Clone, Default)]
pub(super) struct Sessions(Arc<Mutex<HashMap<String, Session>>>);

struct Session {
    ip: IpAddr,
    guid: u64,
    name: String,
    token_hash: u32,
    peer: Option<SocketAddr>,
    expires: Instant,
}

impl Sessions {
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
        if entries.values().any(|session| session.peer.is_some()) {
            return Err("The local game session is already occupied.");
        }

        let token = generate_token().ok_or("Could not create a connection token.")?;
        entries.clear();
        entries.insert(
            token.clone(),
            Session {
                ip,
                guid,
                name,
                token_hash: rage_hash(token.bytes()),
                peer: None,
                expires: Instant::now() + JOIN_TIMEOUT,
            },
        );
        Ok(token)
    }

    pub(super) fn authorizes_http(&self, ip: IpAddr, token: &str) -> bool {
        self.live_entries()
            .get(token)
            .is_some_and(|session| session.ip == ip.to_canonical())
    }

    pub(super) fn allows_token_hash(&self, hash: u32, peer: SocketAddr) -> bool {
        self.live_entries().values().any(|session| {
            session.token_hash == hash
                && session.ip == peer.ip().to_canonical()
                && session.peer.is_none_or(|bound| bound == peer)
        })
    }

    pub(super) fn connect(
        &self,
        peer: SocketAddr,
        guid: &str,
        token: &str,
    ) -> Option<(u16, String)> {
        let guid = guid.parse::<u64>().ok()?;
        let mut entries = self.live_entries();
        let session = entries.get_mut(token)?;
        if session.guid != guid
            || session.ip != peer.ip().to_canonical()
            || session.peer.is_some_and(|bound| bound != peer)
        {
            return None;
        }
        session.peer = Some(peer);
        session.expires = Instant::now() + CONNECTED_TIMEOUT;
        Some((LOCAL_PLAYER_ID, session.name.clone()))
    }

    pub(super) fn disconnect(&self, peer: SocketAddr, id: u16) {
        if id == LOCAL_PLAYER_ID {
            self.live_entries()
                .retain(|_, session| session.peer != Some(peer));
        }
    }

    pub(super) fn touch(&self, peer: SocketAddr, id: u16) -> bool {
        if id != LOCAL_PLAYER_ID {
            return false;
        }
        let mut entries = self.live_entries();
        let Some(session) = entries
            .values_mut()
            .find(|session| session.peer == Some(peer))
        else {
            return false;
        };
        session.expires = Instant::now() + CONNECTED_TIMEOUT;
        true
    }

    fn live_entries(&self) -> MutexGuard<'_, HashMap<String, Session>> {
        let mut sessions = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        sessions.retain(|_, session| session.expires > now);
        sessions
    }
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
        assert_eq!(sessions.connect(peer, "41", &token), None);
        assert_eq!(
            sessions.connect(peer, "42", &token),
            Some((LOCAL_PLAYER_ID, "Local".into()))
        );
        assert!(!sessions.allows_token_hash(hash, other_port));
        assert_eq!(sessions.connect(other_port, "42", &token), None);
        assert!(!sessions.touch(other_port, LOCAL_PLAYER_ID));
        assert!(sessions.touch(peer, LOCAL_PLAYER_ID));
        assert!(sessions.admit(ip, 42, "Local".into()).is_err());

        sessions.disconnect(peer, LOCAL_PLAYER_ID);
        assert!(!sessions.authorizes_http(ip, &token));
        assert!(sessions.admit(ip, 42, "Local".into()).is_ok());
    }
}
