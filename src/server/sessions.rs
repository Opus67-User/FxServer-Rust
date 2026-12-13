use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::{Duration, Instant},
};

use crate::{hash::rage_hash, resources::RegistryOrder};

use super::voice::Voice;

const JOIN_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECTED_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Clone)]
pub(crate) struct Sessions {
    capacity: u16,
    entries: Arc<Mutex<Registry>>,
    voice: Option<Voice>,
}

struct Registry {
    slots: Vec<Option<Session>>,
    by_id: HashMap<u16, usize>,
    next_net_id: u16,
    legacy_host: Option<PlayerSnapshot>,
    order: RegistryOrder,
    connecting: HashMap<u32, ConnectingPlayer>,
    next_temporary_id: u32,
    dropping_slots: HashSet<usize>,
    player_updates: VecDeque<PlayerUpdate>,
}

impl Registry {
    fn remove(&mut self, index: usize) {
        if let Some(session) = self.slots[index].take() {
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
            if !self.by_id.contains_key(&id) {
                return id;
            }
        }
    }
}

struct ConnectingPlayer {
    identifiers: Arc<[String]>,
    card_token: String,
    guid: u64,
    name: String,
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
    identifiers: Arc<[String]>,
    id: Option<u16>,
    ip: IpAddr,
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

    fn ping(self) -> i32 {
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
    pub(super) fn new(capacity: u16) -> Self {
        Self {
            capacity,
            entries: Arc::new(Mutex::new(Registry {
                slots: std::iter::repeat_with(|| None)
                    .take(usize::from(capacity))
                    .collect(),
                by_id: HashMap::new(),
                next_net_id: 1,
                legacy_host: None,
                order: RegistryOrder::new(),
                connecting: HashMap::new(),
                next_temporary_id: 0x1_0000,
                dropping_slots: HashSet::new(),
                player_updates: VecDeque::new(),
            })),
            voice: None,
        }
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
        self.connected_player(id, |session| {
            (session.ip == ip.to_canonical() && session.name == name).then(|| PlayerSnapshot {
                id,
                lifetime: Arc::downgrade(&session.lifetime),
            })
        })?
    }

    pub(super) fn capacity(&self) -> u16 {
        self.capacity
    }

    pub(super) fn reserve_connecting(
        &self,
        ip: IpAddr,
        guid: u64,
        name: String,
        identifiers: Arc<[String]>,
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
                identifiers,
                guid,
                name,
                ip,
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
        self.live_entries()
            .connecting
            .iter()
            .find_map(|(&id, player)| {
                (player.ip == ip.to_canonical() && player.card_token == token).then_some(id)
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
            Arc::from([format!("ip:{}", ip.to_canonical())]),
            None,
            None,
        )
    }

    pub(super) fn admit_with_source(
        &self,
        ip: IpAddr,
        guid: u64,
        name: String,
        identifiers: Arc<[String]>,
        reservation: Option<&ConnectingPlayerGuard>,
        cfx: Option<crate::escrow::Client>,
    ) -> Result<String, &'static str> {
        let ip = ip.to_canonical();
        if !ip.is_loopback() {
            return Err("Local game sessions are restricted to loopback.");
        }

        let mut entries = self.live_entries();
        let same_guid = entries.slots.iter().enumerate().find_map(|(index, entry)| {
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
                .slots
                .iter()
                .enumerate()
                .find_map(|(index, slot)| {
                    (slot.is_none() && !entries.dropping_slots.contains(&index)).then_some(index)
                })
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
            if entries
                .slots
                .iter()
                .flatten()
                .any(|entry| entry.token_hash == token_hash)
            {
                continue;
            }

            if entries.slots[index].is_none() {
                entries.order.insert(guid.to_string());
            }
            let now = Instant::now();
            let name = reservation
                .and_then(|entry| entries.connecting.get(&entry.id))
                .map_or(name, |entry| entry.name.clone());
            entries.slots[index] = Some(Session {
                _cfx: cfx,
                identifiers,
                id: None,
                ip,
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
        let ip = ip.to_canonical();
        self.live_entries()
            .slots
            .iter()
            .flatten()
            .any(|session| !session.dropping && session.ip == ip && session.token == token)
    }

    pub(super) fn allows_token_hash(&self, hash: u32, peer: SocketAddr) -> bool {
        let ip = peer.ip().to_canonical();
        let mut authorized = false;
        for session in self.live_entries().slots.iter().flatten() {
            let matches = !session.dropping && session.token_hash == hash && session.ip == ip;
            if session.peer == Some(peer) {
                return matches;
            }
            authorized |= matches && session.peer.is_none();
        }
        authorized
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
        let mut entries = self.live_entries();
        let (index, session) = match_session(&mut entries.slots, peer, guid, token)?;
        let slot_index = player_id(index);
        let id = match session.id {
            Some(id) => id,
            None if onesync => entries.allocate_net_id(),
            None => slot_index,
        };
        entries.by_id.insert(id, index);
        let session = entries.slots[index].as_mut()?;
        let now = Instant::now();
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

    pub(super) fn validate_pending(&self, peer: SocketAddr, guid: &str, token: &str) -> bool {
        let mut entries = self.live_entries();
        let Some((_, session)) = match_session(&mut entries.slots, peer, guid, token) else {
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
        if let Some((index, session)) = match_session(&mut entries.slots, peer, guid, token)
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

    pub(super) fn connected_count(&self) -> usize {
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

    pub(super) fn player_status(&self) -> Vec<(u16, String, String, i32)> {
        self.live_entries()
            .slots
            .iter()
            .filter_map(|entry| {
                let session = entry.as_ref()?;
                session.id.filter(|_| !session.dropping).map(|id| {
                    (
                        id,
                        session.name.clone(),
                        format!("ip:{}", session.ip),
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
                let session = entries
                    .slots
                    .iter()
                    .flatten()
                    .find(|session| session.guid == guid)?;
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
        let entries = self.live_entries();
        entries
            .connecting
            .get(&id)
            .map(|entry| entry.name.clone())
            .or_else(|| {
                entries
                    .slots
                    .iter()
                    .flatten()
                    .find(|session| session.temporary_id == Some(id))
                    .map(|session| session.name.clone())
            })
    }

    pub(crate) fn has_player(&self, id: u16) -> bool {
        self.connected_player(id, |_| ()).is_some()
    }

    pub(crate) fn player_guid(&self, id: u32) -> Option<String> {
        u16::try_from(id)
            .ok()
            .and_then(|id| self.connected_player(id, |session| session.guid.to_string()))
            .or_else(|| self.connecting_player(id, |entry| entry.guid.to_string()))
    }

    pub(crate) fn player_endpoint(&self, id: u32) -> Option<String> {
        u16::try_from(id)
            .ok()
            .and_then(|id| self.connected_player(id, |session| session.ip.to_string()))
            .or_else(|| self.connecting_player(id, |entry| entry.ip.to_string()))
    }

    pub(crate) fn player_identifiers(&self, id: u32) -> Option<Arc<[String]>> {
        u16::try_from(id)
            .ok()
            .and_then(|id| self.connected_player(id, |session| session.identifiers.clone()))
            .or_else(|| self.connecting_player(id, |entry| entry.identifiers.clone()))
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
        entries.dropping_slots.remove(&slot_index);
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
                .then(|| (player.id, session.identifiers.clone()))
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
        let entries = self.live_entries();
        (entries.connecting.contains_key(&id)
            || entries
                .slots
                .iter()
                .flatten()
                .any(|session| session.peer.is_none() && session.temporary_id == Some(id)))
        .then(PeerStatistics::default)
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

    fn connecting_player<T>(
        &self,
        id: u32,
        read: impl FnOnce(&ConnectingPlayer) -> T,
    ) -> Option<T> {
        if id < 0x1_0000 {
            return None;
        }
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.connecting.get(&id).map(read)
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
        let now = Instant::now();
        for index in 0..entries.slots.len() {
            if entries.slots[index]
                .as_ref()
                .is_some_and(|session| !session.dropping && session.expires <= now)
            {
                entries.remove(index);
            }
        }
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
            !session.dropping
                && session.token == token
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
    fn keeps_a_dropped_network_id_reserved_until_transport_cleanup() {
        let sessions = Sessions::default();
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let first = SocketAddr::new(ip, 30121);
        let token = sessions.admit(ip, 42, "First".into()).unwrap();
        assert_eq!(sessions.connect(first, "42", &token).unwrap().0, 1);
        let original = sessions.connected_snapshot(1).unwrap();

        assert!(sessions.begin_drop(&original));
        assert!(!sessions.begin_drop(&original));
        sessions.disconnect(first, 1);
        assert!(sessions.has_player(1));
        sessions.finish_drop(original.clone(), b"Dropped.".to_vec());
        assert_eq!(original.id(), None);
        assert!(sessions.admit(ip, 43, "Second".into()).is_err());
        let Some(PlayerUpdate::Dropped {
            player,
            reason,
            slot_index,
        }) = sessions.take_player_updates().pop_front()
        else {
            panic!("missing pending drop");
        };
        assert_eq!(reason, b"Dropped.");
        assert!(player.same_session(&original));

        sessions.release_dropped_slot(slot_index);
        let second = SocketAddr::new(ip, 30122);
        let token = sessions.admit(ip, 43, "Second".into()).unwrap();
        assert_eq!(sessions.connect(second, "43", &token).unwrap().0, 1);
        assert!(!sessions.begin_drop(&original));
        assert_eq!(sessions.player_name(1).as_deref(), Some("Second"));
    }

    #[test]
    fn tracks_last_message_online_time_and_peer_ping_independently() {
        let sessions = Sessions::default();
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let peer = SocketAddr::new(ip, 30121);
        let other_port = SocketAddr::new(ip, 30122);
        let token = sessions.admit(ip, 42, "Local".into()).unwrap();
        assert_eq!(sessions.player_ping(1), None);
        assert_eq!(sessions.player_last_message(1), None);
        assert_eq!(sessions.player_time_online(1), None);
        assert!(sessions.connect(peer, "42", &token).is_some());

        let now = Instant::now();
        {
            let mut entries = sessions.live_entries();
            let session = entries.slots[0].as_mut().unwrap();
            session.first_seen = now - Duration::from_secs(8);
            session.last_seen = now - Duration::from_secs(3);
        }
        let statistics = PeerStatistics([32_768, 4_096, u32::MAX, 32, 3, 31, 4, 150]);
        sessions.update_player_peer_statistics([(1, peer, statistics)]);
        sessions.update_player_peer_statistics([(1, other_port, PeerStatistics::default())]);
        assert_eq!(sessions.player_ping(1), Some(32));
        let snapshot = sessions.player_peer_statistics(1).unwrap();
        for (index, expected) in statistics.0.into_iter().enumerate() {
            assert_eq!(snapshot.value(index as u8), Some(expected as i32));
        }
        assert!(sessions.player_last_message(1).unwrap() >= 3000);
        assert_eq!(sessions.player_time_online(1), Some(5));

        assert!(sessions.touch(peer, 1));
        assert!(sessions.player_time_online(1).unwrap() >= 8);
        sessions.disconnect(peer, 1);
        assert_eq!(sessions.player_ping(1), None);
        assert_eq!(sessions.player_last_message(1), None);
        assert_eq!(sessions.player_time_online(1), None);
    }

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
        assert_eq!(sessions.player_guid(1), None);
        assert_eq!(sessions.player_endpoint(1), None);
        assert_eq!(sessions.player_identifiers(1), None);
        assert_eq!(sessions.connect(peer, "41", &token), None);
        assert_eq!(
            sessions.connect(peer, "42", &token),
            Some((1, "Local".into()))
        );
        assert_eq!(sessions.player_guid(1).as_deref(), Some("42"));
        assert_eq!(sessions.player_endpoint(1).as_deref(), Some("127.0.0.1"));
        assert_eq!(&*sessions.player_identifiers(1).unwrap(), ["ip:127.0.0.1"]);
        assert!(!sessions.allows_token_hash(hash, other_port));
        assert_eq!(sessions.connect(other_port, "42", &token), None);
        assert!(!sessions.touch(other_port, 1));
        assert!(sessions.touch(peer, 1));
        assert!(sessions.admit(ip, 42, "Local".into()).is_err());

        sessions.disconnect(peer, 1);
        assert_eq!(sessions.player_guid(1), None);
        assert_eq!(sessions.player_endpoint(1), None);
        assert_eq!(sessions.player_identifiers(1), None);
        assert!(!sessions.authorizes_http(ip, &token));
        assert!(sessions.admit(ip, 42, "Local".into()).is_ok());
    }

    #[test]
    fn revokes_dropping_player_token_before_removing_the_registry_entry() {
        let sessions = Sessions::new(1);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let peer = SocketAddr::new(ip, 30121);
        let token = sessions.admit(ip, 101, "Alpha".into()).unwrap();
        let hash = rage_hash(token.bytes());
        assert_eq!(
            sessions.connect(peer, "101", &token),
            Some((1, "Alpha".into()))
        );

        assert!(sessions.authorizes_http(ip, &token));
        assert!(sessions.allows_token_hash(hash, peer));
        let dropping = sessions.begin_transport_drop(1, peer).unwrap();
        assert!(sessions.player_snapshot().is_empty());
        assert_eq!(sessions.connected_count(), 0);
        assert_eq!(sessions.player_name(1).as_deref(), Some("Alpha"));
        assert!(!sessions.authorizes_http(ip, &token));
        assert!(!sessions.allows_token_hash(hash, peer));
        assert_eq!(sessions.connect(peer, "101", &token), None);

        sessions.disconnect_snapshot(&dropping);
        assert_eq!(sessions.player_name(1), None);
        let replacement = sessions.admit(ip, 101, "Beta".into()).unwrap();
        assert_eq!(
            sessions.connect(peer, "101", &replacement),
            Some((1, "Beta".into()))
        );
        sessions.disconnect_snapshot(&dropping);
        assert_eq!(sessions.player_name(1).as_deref(), Some("Beta"));
    }

    #[test]
    fn allocates_new_onesync_ids_when_a_slot_is_reused_and_skips_active_ids_at_wrap() {
        let sessions = Sessions::new(2);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let first = SocketAddr::new(ip, 30121);
        let second = SocketAddr::new(ip, 30122);
        let connect = |peer, guid: u64| {
            let token = sessions.admit(ip, guid, format!("Player {guid}")).unwrap();
            sessions
                .connect_session(peer, &guid.to_string(), &token, true)
                .unwrap()
        };
        let alpha = connect(first, 101);
        let beta = connect(second, 102);
        assert_eq!((alpha.identity.net_id(), alpha.slot_index), (1, 1));
        assert_eq!((beta.identity.net_id(), beta.slot_index), (2, 2));
        sessions.disconnect(second, beta.identity.net_id());
        let rejoined = connect(second, 102);
        assert_eq!((rejoined.identity.net_id(), rejoined.slot_index), (3, 2));
        assert_eq!(sessions.player_name(2), None);
        assert_eq!(sessions.player_name(3).as_deref(), Some("Player 102"));
        sessions.update_player_peer_statistics([(
            3,
            second,
            PeerStatistics([0, 0, 0, 35, 0, 0, 0, 0]),
        )]);
        assert_eq!(sessions.player_ping(3), Some(35));
        assert_eq!(
            sessions
                .rename_player(3, "Rejoined".into(), "fixture")
                .as_deref(),
            Some("Player 102")
        );
        assert!(sessions.begin_drop(&rejoined.identity));
        sessions.finish_drop(rejoined.identity, b"Stopped.".to_vec());
        assert!(sessions.admit(ip, 103, "Player 103".into()).is_err());
        let Some(PlayerUpdate::Dropped { slot_index, .. }) =
            sessions.take_player_updates().pop_back()
        else {
            panic!("missing pending drop");
        };
        assert_eq!(slot_index, 1);
        sessions.release_dropped_slot(slot_index);
        sessions.live_entries().next_net_id = u16::MAX - 1;
        let last = connect(second, 103);
        assert_eq!((last.identity.net_id(), last.slot_index), (u16::MAX - 1, 2));
        sessions.disconnect(second, last.identity.net_id());
        let wrapped = connect(second, 104);
        assert_eq!((wrapped.identity.net_id(), wrapped.slot_index), (2, 2));
        assert_eq!(sessions.player_name(1).as_deref(), Some("Player 101"));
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
        let snapshot = sessions.player_snapshot();
        assert_eq!(
            snapshot
                .iter()
                .filter_map(PlayerSnapshot::id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );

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
        assert_eq!(snapshot[0].id(), None);
        assert_eq!(snapshot[1].id(), Some(2));
        assert_eq!(sessions.player_name(1).as_deref(), Some("Gamma"));
    }

    #[test]
    fn signed_identifiers_follow_the_reservation_and_expire_with_the_peer() {
        let sessions = Sessions::default();
        let peer: SocketAddr = "127.0.0.1:30121".parse().unwrap();
        let ids: Arc<[String]> = Arc::from([
            "license:fixture".into(),
            "steam:1234".into(),
            "ip:127.0.0.1".into(),
        ]);
        let pending = sessions
            .reserve_connecting(peer.ip(), 42, "Test".into(), ids.clone())
            .unwrap();
        let temporary = pending.id;
        assert_eq!(sessions.player_identifiers(temporary).as_ref(), Some(&ids));
        let token = sessions
            .admit_with_source(
                peer.ip(),
                42,
                "Test".into(),
                ids.clone(),
                Some(&pending),
                None,
            )
            .unwrap();
        drop(pending);
        assert!(sessions.player_identifiers(temporary).is_none());
        sessions.connect(peer, "42", &token).unwrap();
        let snapshot = sessions.connected_snapshot(1).unwrap();
        assert_eq!(sessions.player_identifiers(1), Some(ids.clone()));
        assert_eq!(sessions.command_principals(&snapshot), Some((1, ids)));
        sessions.disconnect(peer, 1);
        assert!(sessions.player_identifiers(1).is_none());
        assert!(sessions.command_principals(&snapshot).is_none());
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
            entries.slots[1].as_mut().unwrap().expires = Instant::now();
        }

        assert!(!sessions.authorizes_http(ip, &expired));
        assert!(sessions.admit(ip, 103, "New".into()).is_ok());
        assert_eq!(
            sessions.connect(peer, "101", &replacement),
            Some((1, "Replacement".into()))
        );
        {
            let mut entries = sessions.live_entries();
            entries.slots[0].as_mut().unwrap().expires = Instant::now();
        }
        assert!(!sessions.touch(peer, 1));
        assert!(sessions.connected_players().is_empty());
    }
}
