use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::{Duration, Instant},
};

use crate::{
    config::{SharedStartupState, StartupState},
    hash::rage_hash,
    resources::RegistryOrder,
};

use super::voice::Voice;

const MAX_DECOY_IDS: usize = 64;
const JOIN_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const PEER_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECTED_TIMEOUT: Duration = Duration::from_secs(PEER_TIMEOUT.as_secs() + 15);

#[derive(Clone)]
pub(crate) struct Sessions {
    commerce: Option<super::commerce::Service>,
    online: bool,
    capacity: u16,
    entries: Arc<Mutex<Registry>>,
    voice: Option<Voice>,
    proxies: Option<SharedStartupState>,
}

struct Registry {
    slots: Vec<Option<Session>>,
    next_expiry: Option<Instant>,
    by_id: HashMap<u16, usize>,
    by_token_hash: HashMap<u32, usize>,
    by_guid: HashMap<u64, usize>,
    peers: HashSet<SocketAddr>,
    free_slots: BTreeSet<usize>,
    next_net_id: u16,
    decoy_ids: VecDeque<u16>,
    legacy_host: Option<PlayerSnapshot>,
    order: RegistryOrder,
    connecting: HashMap<u32, ConnectingPlayer>,
    next_temporary_id: u32,
    dropping_slots: HashSet<usize>,
    player_updates: VecDeque<PlayerUpdate>,
}

impl Registry {
    fn session_for_peer(&self, hash: u32, peer: SocketAddr, via_proxy: bool) -> Option<usize> {
        let &index = self.by_token_hash.get(&hash)?;
        let session = self.slots[index].as_ref()?;
        if session.dropping || !(via_proxy || session.accepts_ip(peer.ip())) {
            return None;
        }
        let allowed = match session.peer {
            Some(bound) => bound == peer,
            None => !self.peers.contains(&peer),
        };
        allowed.then_some(index)
    }

    fn track_expiry(&mut self, expires: Instant) {
        if self.next_expiry.is_none_or(|next| expires < next) {
            self.next_expiry = Some(expires);
        }
    }

    fn expire(&mut self, now: Instant) {
        if self.next_expiry.is_none_or(|next| next > now) {
            return;
        }
        self.next_expiry = None;
        for index in 0..self.slots.len() {
            let Some(session) = self.slots[index].as_ref().filter(|s| !s.dropping) else {
                continue;
            };
            if session.expires <= now {
                self.remove(index);
            } else {
                self.track_expiry(session.expires);
            }
        }
    }

    fn remove(&mut self, index: usize) {
        if let Some(session) = self.slots[index].take() {
            self.by_token_hash.remove(&session.token_hash);
            self.by_guid.remove(&session.guid);
            if let Some(peer) = session.peer {
                self.peers.remove(&peer);
            }
            if !self.dropping_slots.contains(&index) {
                self.free_slots.insert(index);
            }
            if let Some(id) = session.id {
                self.by_id.remove(&id);
            }
            self.order.remove(&session.guid.to_string());
        }
    }

    fn allocate_net_id(&mut self) -> u16 {
        loop {
            let id = self.next_net_id;
            self.next_net_id = if id == u16::MAX - 1 { 1 } else { id + 1 };
            if !self.by_id.contains_key(&id) && !self.decoy_ids.contains(&id) {
                return id;
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct PlayerIdentity {
    pub(super) identifiers: Arc<[String]>,
    pub(super) tokens: Arc<[String]>,
    pub(super) commerce: super::commerce::Account,
}

struct ConnectingPlayer {
    identity: PlayerIdentity,
    card_token: String,
    guid: u64,
    name: String,
    ip: IpAddr,
    proxied: bool,
}

struct JoiningPlayer<'a> {
    identity: &'a PlayerIdentity,
    guid: u64,
    name: &'a str,
    ip: IpAddr,
}

pub(super) struct ConnectingPlayerGuard {
    entries: Arc<Mutex<Registry>>,
    pub(super) id: u32,
    pub(super) card_token: String,
}

impl Drop for ConnectingPlayerGuard {
    fn drop(&mut self) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .connecting
            .remove(&self.id);
    }
}

struct Session {
    _cfx: Option<crate::escrow::Client>,
    identity: PlayerIdentity,
    id: Option<u16>,
    ip: IpAddr,
    proxied: bool,
    guid: u64,
    name: String,
    token: String,
    token_hash: u32,
    peer: Option<SocketAddr>,
    dropping: bool,
    temporary_id: Option<u32>,
    first_seen: Instant,
    last_seen: Instant,
    peer_statistics: Option<PeerStatistics>,
    expires: Instant,
    lifetime: Arc<()>,
}

impl Session {
    fn accepts_ip(&self, ip: IpAddr) -> bool {
        self.proxied || self.ip == ip.to_canonical()
    }
}

pub(super) enum PlayerUpdate {
    Renamed {
        player: PlayerSnapshot,
        old_name: String,
        name: String,
        resource: String,
    },
    Dropped {
        player: PlayerSnapshot,
        reason: Vec<u8>,
        slot_index: usize,
    },
    Replaced(PlayerSnapshot),
}

#[derive(Clone)]
pub(crate) struct PlayerSnapshot {
    id: u16,
    lifetime: Weak<()>,
}

pub(super) struct ConnectedPlayer {
    pub(super) identity: PlayerSnapshot,
    pub(super) slot_index: u16,
    pub(super) name: String,
    pub(super) previous: Option<u32>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PeerStatistics(pub(super) [u32; 8]);

impl PeerStatistics {
    pub(crate) fn value(self, index: u8) -> Option<i32> {
        self.0.get(usize::from(index)).map(|&word| word as i32)
    }

    pub(super) fn ping(self) -> i32 {
        self.0[3] as i32
    }
}

impl PlayerSnapshot {
    pub(crate) fn id(&self) -> Option<u16> {
        self.lifetime.upgrade().map(|_| self.id)
    }

    pub(super) fn net_id(&self) -> u16 {
        self.id
    }

    pub(super) fn same_session(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.lifetime, &other.lifetime)
    }
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new(1)
    }
}

impl Sessions {
    #[cfg(test)]
    pub(crate) fn with_test_player_tokens(tokens: &[&str]) -> Self {
        let sessions = Self::default();
        let peer: SocketAddr = "127.0.0.1:30121".parse().unwrap();
        let identity = PlayerIdentity {
            identifiers: Arc::from(["fivem:123".into()]),
            commerce: Default::default(),
            tokens: tokens.iter().map(|value| value.to_string()).collect(),
        };
        let token = sessions
            .admit_with_source(peer.ip(), 42, "Test".into(), identity, None, None)
            .unwrap();
        sessions.connect(peer, "42", &token).unwrap();
        sessions
    }

    #[cfg(test)]
    pub(crate) fn with_test_store(self) -> Self {
        self.with_commerce(Some(
            super::commerce::Service::start(|user| (user == 123).then(|| HashSet::from([42])))
                .unwrap(),
        ))
    }

    pub(super) fn new(capacity: u16) -> Self {
        Self {
            capacity,
            commerce: None,
            online: false,
            entries: Arc::new(Mutex::new(Registry {
                next_expiry: None,
                slots: std::iter::repeat_with(|| None)
                    .take(usize::from(capacity))
                    .collect(),
                by_id: HashMap::new(),
                by_token_hash: HashMap::new(),
                by_guid: HashMap::new(),
                peers: HashSet::new(),
                free_slots: (0..usize::from(capacity)).collect(),
                next_net_id: 1,
                decoy_ids: VecDeque::new(),
                legacy_host: None,
                order: RegistryOrder::new(),
                connecting: HashMap::new(),
                next_temporary_id: 0x1_0000,
                dropping_slots: HashSet::new(),
                player_updates: VecDeque::new(),
            })),
            voice: None,
            proxies: None,
        }
    }

    pub(super) fn with_proxies(mut self, state: SharedStartupState) -> Self {
        self.proxies = Some(state);
        self
    }

    pub(super) fn trusts_proxy(&self, ip: IpAddr) -> bool {
        self.proxies
            .as_ref()
            .is_some_and(|state| StartupState::read(state).is_status_proxy(ip.to_canonical()))
    }

    pub(super) fn with_commerce(mut self, commerce: Option<super::commerce::Service>) -> Self {
        self.commerce = commerce;
        self
    }

    pub(super) fn with_online(mut self, online: bool) -> Self {
        self.online = online;
        self
    }

    pub(super) fn allows_peer(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        ip.is_loopback() || (self.online && ip.is_ipv4())
    }

    pub(super) fn with_voice(mut self, voice: Option<Voice>) -> Self {
        self.voice = voice;
        self
    }

    pub(super) fn set_legacy_host(&self, id: u16) {
        let mut entries = self.live_entries();
        entries.legacy_host = entries
            .by_id
            .get(&id)
            .and_then(|&index| entries.slots.get(index))
            .and_then(Option::as_ref)
            .filter(|session| session.peer.is_some())
            .map(|session| session.snapshot(id));
    }

    pub(crate) fn legacy_host_id(&self) -> Option<u16> {
        self.live_entries()
            .legacy_host
            .as_ref()
            .and_then(PlayerSnapshot::id)
    }

    pub(crate) fn voice(&self) -> Option<&Voice> {
        self.voice.as_ref()
    }

    pub(super) fn voice_snapshot(&self, id: u16, ip: IpAddr, name: &str) -> Option<PlayerSnapshot> {
        let via_proxy = self.trusts_proxy(ip);
        self.connected_player(id, |session| {
            ((via_proxy || session.accepts_ip(ip)) && session.name == name).then(|| {
                PlayerSnapshot {
                    id,
                    lifetime: Arc::downgrade(&session.lifetime),
                }
            })
        })?
    }

    pub(super) fn capacity(&self) -> u16 {
        self.capacity
    }

    pub(super) fn replace(&self, guid: u64) {
        let mut entries = self.live_entries();
        let Some(&index) = entries.by_guid.get(&guid) else {
            return;
        };
        let session = entries.slots[index]
            .as_ref()
            .expect("indexed GUID has a session");
        let player = session.peer.and(session.id).map(|id| session.snapshot(id));
        match player {
            Some(_) if session.dropping => {}
            Some(player) => entries
                .player_updates
                .push_back(PlayerUpdate::Replaced(player)),
            None => entries.remove(index),
        }
    }

    pub(super) fn has_guid(&self, guid: u64) -> bool {
        self.live_entries().by_guid.contains_key(&guid)
    }

    pub(super) fn reserve_connecting(
        &self,
        ip: IpAddr,
        proxied: bool,
        guid: u64,
        name: String,
        identity: PlayerIdentity,
    ) -> Result<ConnectingPlayerGuard, &'static str> {
        let mut entries = self.live_entries();
        if entries.connecting.values().any(|entry| entry.guid == guid) {
            return Err("A client with this GUID already has a session.");
        }
        if entries.connecting.len() >= usize::from(self.capacity) {
            return Err("The local game server is full.");
        }
        let id = entries.next_temporary_id;
        entries.next_temporary_id = id.checked_add(1).ok_or("Temporary player IDs exhausted.")?;
        let card_token = generate_token().ok_or("Could not create a card token.")?;
        entries.connecting.insert(
            id,
            ConnectingPlayer {
                identity,
                guid,
                name,
                ip: ip.to_canonical(),
                proxied,
                card_token: card_token.clone(),
            },
        );
        Ok(ConnectingPlayerGuard {
            entries: Arc::clone(&self.entries),
            id,
            card_token,
        })
    }

    pub(super) fn card_source(&self, ip: IpAddr, token: &str) -> Option<u32> {
        let via_proxy = self.trusts_proxy(ip);
        self.live_entries()
            .connecting
            .iter()
            .find_map(|(&id, player)| {
                ((via_proxy || player.proxied || player.ip == ip.to_canonical())
                    && player.card_token == token)
                    .then_some(id)
            })
    }

    #[cfg(test)]
    pub(super) fn admit(
        &self,
        ip: IpAddr,
        guid: u64,
        name: String,
    ) -> Result<String, &'static str> {
        self.admit_with_source(
            ip,
            guid,
            name,
            PlayerIdentity {
                identifiers: Arc::from([format!("ip:{}", ip.to_canonical())]),
                tokens: Arc::default(),
                commerce: Default::default(),
            },
            None,
            None,
        )
    }

    pub(super) fn admit_with_source(
        &self,
        ip: IpAddr,
        guid: u64,
        name: String,
        identity: PlayerIdentity,
        reservation: Option<&ConnectingPlayerGuard>,
        cfx: Option<crate::escrow::Client>,
    ) -> Result<String, &'static str> {
        let ip = ip.to_canonical();
        if !self.allows_peer(ip) {
            return Err("Local game sessions are restricted to loopback.");
        }

        let mut entries = self.live_entries();
        let index = if let Some(&index) = entries.by_guid.get(&guid) {
            let session = entries.slots[index]
                .as_ref()
                .expect("indexed GUID has a session");
            if session.peer.is_some() || session.ip != ip {
                return Err("A client with this GUID already has a session.");
            }
            index
        } else {
            *entries
                .free_slots
                .first()
                .ok_or("The local game server is full.")?
        };

        for _ in 0..8 {
            let token = cfx
                .as_ref()
                .map(|client| client.token.clone())
                .or_else(|| reservation.map(|entry| entry.card_token.clone()))
                .or_else(generate_token)
                .ok_or("Could not create a connection token.")?;
            let token_hash = rage_hash(token.bytes());
            if entries.by_token_hash.contains_key(&token_hash) {
                continue;
            }

            if let Some(previous) = entries.slots[index]
                .as_ref()
                .map(|session| session.token_hash)
            {
                entries.by_token_hash.remove(&previous);
            } else {
                entries.free_slots.remove(&index);
                entries.by_guid.insert(guid, index);
                entries.order.insert(guid.to_string());
            }
            entries.by_token_hash.insert(token_hash, index);
            let now = Instant::now();
            entries.track_expiry(now + JOIN_TIMEOUT);
            let (name, proxied) = reservation
                .and_then(|entry| entries.connecting.get(&entry.id))
                .map_or((name, false), |entry| (entry.name.clone(), entry.proxied));
            entries.slots[index] = Some(Session {
                _cfx: cfx,
                identity,
                id: None,
                ip,
                proxied,
                guid,
                name,
                token: token.clone(),
                token_hash,
                peer: None,
                dropping: false,
                temporary_id: reservation.map(|entry| entry.id),
                first_seen: now,
                last_seen: now,
                peer_statistics: None,
                expires: now + JOIN_TIMEOUT,
                lifetime: Arc::new(()),
            });
            return Ok(token);
        }
        Err("Could not create a connection token.")
    }

    pub(super) fn authorizes_http(&self, ip: IpAddr, token: &str) -> bool {
        let via_proxy = self.trusts_proxy(ip);
        let hash = rage_hash(token.bytes());
        let mut entries = self.live_entries();
        let Some(&slot) = entries.by_token_hash.get(&hash) else {
            return false;
        };
        let Some(session) = entries.slots[slot].as_mut().filter(|session| {
            !session.dropping && (via_proxy || session.accepts_ip(ip)) && session.token == token
        }) else {
            return false;
        };
        if session.peer.is_none() {
            session.expires = Instant::now() + JOIN_TIMEOUT;
        }
        true
    }

    pub(super) fn allows_token_hash(&self, hash: u32, peer: SocketAddr) -> bool {
        let via_proxy = self.trusts_proxy(peer.ip());
        self.live_entries()
            .session_for_peer(hash, peer, via_proxy)
            .is_some()
    }

    #[cfg(test)]
    pub(super) fn connect(
        &self,
        peer: SocketAddr,
        guid: &str,
        token: &str,
    ) -> Option<(u16, String)> {
        self.connect_session(peer, guid, token, false)
            .map(|player| (player.identity.net_id(), player.name))
    }

    pub(super) fn connect_session(
        &self,
        peer: SocketAddr,
        guid: &str,
        token: &str,
        onesync: bool,
    ) -> Option<ConnectedPlayer> {
        let via_proxy = self.trusts_proxy(peer.ip());
        let mut entries = self.live_entries();
        let (index, session) = match_session(&mut entries, peer, via_proxy, guid, token)?;
        let slot_index = player_id(index);
        let id = match session.id {
            Some(id) => id,
            None if onesync => entries.allocate_net_id(),
            None => slot_index,
        };
        entries.by_id.insert(id, index);
        entries.peers.insert(peer);
        let now = Instant::now();
        entries.track_expiry(now + CONNECTED_TIMEOUT);
        let session = entries.slots[index].as_mut()?;
        session.id = Some(id);
        session.peer = Some(peer);
        session.last_seen = now;
        session.expires = now + CONNECTED_TIMEOUT;
        Some(ConnectedPlayer {
            identity: session.snapshot(id),
            slot_index,
            name: session.name.clone(),
            previous: session.temporary_id.take(),
        })
    }

    pub(crate) fn reserve_decoy_id(&self) -> u16 {
        let mut entries = self.live_entries();
        let id = entries.allocate_net_id();
        if entries.decoy_ids.len() == MAX_DECOY_IDS {
            entries.decoy_ids.pop_front();
        }
        entries.decoy_ids.push_back(id);
        id
    }

    pub(super) fn validate_pending(&self, peer: SocketAddr, guid: &str, token: &str) -> bool {
        let via_proxy = self.trusts_proxy(peer.ip());
        let mut entries = self.live_entries();
        let Some((_, session)) = match_session(&mut entries, peer, via_proxy, guid, token) else {
            return false;
        };
        if session.peer.is_some() {
            return false;
        }
        session.expires = Instant::now() + JOIN_TIMEOUT;
        true
    }

    pub(super) fn cancel_pending(&self, peer: SocketAddr, guid: &str, token: &str) {
        let via_proxy = self.trusts_proxy(peer.ip());
        let mut entries = self.live_entries();
        if let Some((index, session)) = match_session(&mut entries, peer, via_proxy, guid, token)
            && session.peer.is_none()
        {
            entries.remove(index);
        }
    }

    pub(super) fn disconnect(&self, peer: SocketAddr, id: u16) {
        let mut entries = self.live_entries();
        let Some(&index) = entries.by_id.get(&id) else {
            return;
        };
        if entries
            .slots
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(|session| session.peer == Some(peer) && !session.dropping)
        {
            entries.remove(index);
        }
    }

    pub(super) fn disconnect_snapshot(&self, player: &PlayerSnapshot) {
        let mut entries = self.live_entries();
        let Some(&index) = entries.by_id.get(&player.id) else {
            return;
        };
        if entries
            .slots
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(|session| {
                Weak::ptr_eq(&player.lifetime, &Arc::downgrade(&session.lifetime))
            })
        {
            entries.remove(index);
        }
    }

    pub(super) fn begin_transport_drop(&self, id: u16, peer: SocketAddr) -> Option<PlayerSnapshot> {
        let mut entries = self.live_entries();
        let index = *entries.by_id.get(&id)?;
        let session = entries.slots.get_mut(index)?.as_mut()?;
        if session.peer != Some(peer) || session.dropping {
            return None;
        }
        session.dropping = true;
        Some(PlayerSnapshot {
            id,
            lifetime: Arc::downgrade(&session.lifetime),
        })
    }

    pub(super) fn touch(&self, peer: SocketAddr, id: u16) -> bool {
        let mut entries = self.live_entries();
        let Some(&index) = entries.by_id.get(&id) else {
            return false;
        };
        let Some(session) = entries.slots.get_mut(index).and_then(Option::as_mut) else {
            return false;
        };
        if session.peer != Some(peer) {
            return false;
        }

        let now = Instant::now();
        session.last_seen = now;
        session.expires = now + CONNECTED_TIMEOUT;
        true
    }

    pub(super) fn update_player_peer_statistics(
        &self,
        statistics: impl IntoIterator<Item = (u16, SocketAddr, PeerStatistics)>,
    ) {
        let mut statistics = statistics.into_iter().peekable();
        if statistics.peek().is_none() {
            return;
        }
        let mut entries = self.live_entries();
        for (id, address, statistics) in statistics {
            if let Some(&index) = entries.by_id.get(&id)
                && let Some(Some(session)) = entries.slots.get_mut(index)
                && session.peer == Some(address)
            {
                session.peer_statistics = Some(statistics);
            }
        }
    }

    pub(crate) fn network_sample(&self) -> (usize, Vec<i32>) {
        let entries = self.live_entries();
        let mut count = 0;
        let mut pings = Vec::with_capacity(entries.by_id.len());
        for session in entries
            .slots
            .iter()
            .flatten()
            .filter(|s| s.peer.is_some() && !s.dropping)
        {
            count += 1;
            if let Some(stats) = session.peer_statistics {
                pings.push(stats.ping());
            }
        }
        (count, pings)
    }

    pub(crate) fn has_connected(&self) -> bool {
        self.live_entries()
            .slots
            .iter()
            .flatten()
            .any(|session| session.peer.is_some() && !session.dropping)
    }

    pub(crate) fn connected_count(&self) -> usize {
        self.live_entries()
            .slots
            .iter()
            .flatten()
            .filter(|session| session.peer.is_some() && !session.dropping)
            .count()
    }

    pub(super) fn discovery_players(&self, include_names: bool) -> (usize, Vec<String>) {
        let entries = self.live_entries();
        let mut count = 0;
        let mut names = Vec::new();
        for session in entries.slots.iter().flatten() {
            if session.peer.is_some() && !session.dropping {
                count += 1;
                if include_names {
                    names.push(session.name.clone());
                }
            }
        }
        (count, names)
    }

    pub(crate) fn object_id_clients(&self) -> Vec<(Option<u16>, String)> {
        let entries = self.live_entries();
        entries
            .slots
            .iter()
            .flatten()
            .map(|session| (session.id, session.name.clone()))
            .chain(
                entries
                    .connecting
                    .values()
                    .map(|player| (None, player.name.clone())),
            )
            .collect()
    }

    #[cfg(test)]
    pub(super) fn connected_players(&self) -> Vec<(u16, String)> {
        self.object_id_clients()
            .into_iter()
            .filter_map(|(id, name)| Some((id?, name)))
            .collect()
    }

    pub(super) fn player_status(&self) -> Vec<(u16, String, Arc<[String]>, i32)> {
        self.live_entries()
            .slots
            .iter()
            .filter_map(|entry| {
                let session = entry.as_ref()?;
                session.id.filter(|_| !session.dropping).map(|id| {
                    (
                        id,
                        session.name.clone(),
                        Arc::clone(&session.identity.identifiers),
                        session.peer_statistics.map_or(-1, PeerStatistics::ping),
                    )
                })
            })
            .collect()
    }

    pub(crate) fn player_snapshot(&self) -> Vec<PlayerSnapshot> {
        let entries = self.live_entries();
        entries
            .order
            .names()
            .filter_map(|guid| {
                let guid = guid.parse::<u64>().ok()?;
                let session = entries.slots[*entries.by_guid.get(&guid)?].as_ref()?;
                session
                    .id
                    .filter(|_| !session.dropping)
                    .map(|id| PlayerSnapshot {
                        id,
                        lifetime: Arc::downgrade(&session.lifetime),
                    })
            })
            .collect()
    }

    pub(crate) fn player_name(&self, id: u32) -> Option<String> {
        if let Ok(id) = u16::try_from(id) {
            return self.connected_player(id, |session| session.name.clone());
        }
        self.joining_player(id, |player| player.name.to_owned())
    }

    pub(crate) fn has_player(&self, id: u32) -> bool {
        self.identity(id, |_| ()).is_some()
    }

    pub(crate) fn player_guid(&self, id: u32) -> Option<String> {
        u16::try_from(id)
            .ok()
            .and_then(|id| self.connected_player(id, |session| session.guid.to_string()))
            .or_else(|| self.joining_player(id, |player| player.guid.to_string()))
    }

    pub(crate) fn player_endpoint(&self, id: u32) -> Option<String> {
        u16::try_from(id)
            .ok()
            .and_then(|id| self.connected_player(id, |session| session.ip.to_string()))
            .or_else(|| self.joining_player(id, |player| player.ip.to_string()))
    }

    fn identity<T>(&self, id: u32, read: impl FnOnce(&PlayerIdentity) -> T) -> Option<T> {
        if let Ok(id) = u16::try_from(id) {
            self.connected_player(id, |session| read(&session.identity))
        } else {
            self.joining_player(id, |player| read(player.identity))
        }
    }

    pub(crate) fn player_identifiers(&self, id: u32) -> Option<Arc<[String]>> {
        self.identity(id, |identity| identity.identifiers.clone())
    }

    pub(crate) fn player_tokens(&self, id: u32) -> Option<Arc<[String]>> {
        self.identity(id, |identity| identity.tokens.clone())
    }

    pub(crate) fn load_commerce(&self, id: u32) -> bool {
        self.commerce.as_ref().is_some_and(|service| {
            self.identity(id, |identity| {
                identity
                    .commerce
                    .load(service, &identity.identifiers, Instant::now())
            })
            .unwrap_or(false)
        })
    }

    pub(crate) fn commerce_loaded(&self, id: u32) -> bool {
        self.identity(id, |identity| identity.commerce.loaded())
            .unwrap_or(false)
    }

    pub(crate) fn owns_sku(&self, id: u32, sku: i32) -> bool {
        self.identity(id, |identity| identity.commerce.owns(sku))
            .unwrap_or(false)
    }

    pub(crate) fn connected_snapshot(&self, id: u16) -> Option<PlayerSnapshot> {
        self.connected_player(id, |session| session.snapshot(id))
    }

    pub(crate) fn begin_drop(&self, player: &PlayerSnapshot) -> bool {
        let mut entries = self.live_entries();
        let Some((_, session)) = matching_player(&mut entries, player) else {
            return false;
        };
        !std::mem::replace(&mut session.dropping, true)
    }

    pub(crate) fn finish_drop(&self, player: PlayerSnapshot, reason: Vec<u8>) {
        let mut entries = self.live_entries();
        if let Some((index, _)) = matching_player(&mut entries, &player) {
            entries.player_updates.push_back(PlayerUpdate::Dropped {
                player,
                reason,
                slot_index: index,
            });
            entries.dropping_slots.insert(index);
            entries.remove(index);
        }
    }

    pub(super) fn release_dropped_slot(&self, slot_index: usize) {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.dropping_slots.remove(&slot_index) {
            entries.free_slots.insert(slot_index);
        }
    }

    pub(crate) fn rename_player(&self, id: u32, name: String, resource: &str) -> Option<String> {
        let mut entries = self.live_entries();
        if let Ok(id) = u16::try_from(id) {
            let index = *entries.by_id.get(&id)?;
            let session = entries.slots.get_mut(index)?.as_mut()?;
            session.peer?;
            if session.name == name {
                return None;
            }
            let old_name = std::mem::replace(&mut session.name, name.clone());
            let player = session.snapshot(id);
            entries.player_updates.push_back(PlayerUpdate::Renamed {
                player,
                old_name: old_name.clone(),
                name,
                resource: resource.to_owned(),
            });
            return Some(old_name);
        }

        let old_name = if let Some(player) = entries.connecting.get_mut(&id) {
            if player.name == name {
                return None;
            }
            Some(std::mem::replace(&mut player.name, name.clone()))
        } else {
            None
        };
        if let Some(player) = entries
            .slots
            .iter_mut()
            .flatten()
            .find(|session| session.temporary_id == Some(id))
            && player.name != name
        {
            return Some(std::mem::replace(&mut player.name, name));
        }
        old_name
    }

    pub(super) fn take_player_updates(&self) -> VecDeque<PlayerUpdate> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut entries.player_updates)
    }

    pub(crate) fn command_principals(
        &self,
        player: &PlayerSnapshot,
    ) -> Option<(u16, Arc<[String]>)> {
        self.connected_player(player.id, |session| {
            Weak::ptr_eq(&player.lifetime, &Arc::downgrade(&session.lifetime))
                .then(|| (player.id, session.identity.identifiers.clone()))
        })?
    }

    pub(crate) fn player_ping(&self, id: u16) -> Option<i32> {
        self.connected_player(id, |session| {
            session.peer_statistics.map_or(-1, PeerStatistics::ping)
        })
    }

    pub(crate) fn player_peer_statistics(&self, id: u32) -> Option<PeerStatistics> {
        if let Ok(id) = u16::try_from(id) {
            return self
                .connected_player(id, |session| session.peer_statistics.unwrap_or_default());
        }
        self.joining_player(id, |_| PeerStatistics::default())
    }

    pub(crate) fn player_last_message(&self, id: u16) -> Option<i32> {
        self.connected_player(id, |session| session.last_seen.elapsed().as_millis() as i32)
    }

    pub(crate) fn player_time_online(&self, id: u16) -> Option<i32> {
        self.connected_player(id, |session| {
            session
                .last_seen
                .duration_since(session.first_seen)
                .as_secs() as i32
        })
    }

    fn joining_player<T>(&self, id: u32, read: impl FnOnce(JoiningPlayer<'_>) -> T) -> Option<T> {
        if id < 0x1_0000 {
            return None;
        }
        let entries = self.live_entries();
        let player = entries
            .connecting
            .get(&id)
            .map(|entry| JoiningPlayer {
                identity: &entry.identity,
                guid: entry.guid,
                name: &entry.name,
                ip: entry.ip,
            })
            .or_else(|| {
                entries
                    .slots
                    .iter()
                    .flatten()
                    .find(|session| session.temporary_id == Some(id))
                    .map(|session| JoiningPlayer {
                        identity: &session.identity,
                        guid: session.guid,
                        name: &session.name,
                        ip: session.ip,
                    })
            })?;
        Some(read(player))
    }

    fn connected_player<T>(&self, id: u16, read: impl FnOnce(&Session) -> T) -> Option<T> {
        let entries = self.live_entries();
        let index = *entries.by_id.get(&id)?;
        let session = entries.slots.get(index)?.as_ref()?;
        session.peer.map(|_| read(session))
    }

    fn live_entries(&self) -> MutexGuard<'_, Registry> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.expire(Instant::now());
        entries
    }
}

impl Session {
    fn snapshot(&self, id: u16) -> PlayerSnapshot {
        PlayerSnapshot {
            id,
            lifetime: Arc::downgrade(&self.lifetime),
        }
    }
}

fn matching_player<'a>(
    entries: &'a mut Registry,
    player: &PlayerSnapshot,
) -> Option<(usize, &'a mut Session)> {
    let index = *entries.by_id.get(&player.id)?;
    let session = entries.slots.get_mut(index)?.as_mut()?;
    session
        .snapshot(player.id)
        .same_session(player)
        .then_some((index, session))
}

fn match_session<'a>(
    entries: &'a mut Registry,
    peer: SocketAddr,
    via_proxy: bool,
    guid: &str,
    token: &str,
) -> Option<(usize, &'a mut Session)> {
    let guid = guid.parse::<u64>().ok()?;
    let index = entries.session_for_peer(rage_hash(token.bytes()), peer, via_proxy)?;
    let session = entries.slots[index].as_mut()?;
    (session.guid == guid && session.token == token).then_some((index, session))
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
mod tests;

#[cfg(test)]
mod admission_profile;
