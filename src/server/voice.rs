mod access;
mod listener;
mod routing;
mod udp;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};

use super::PlayerSnapshot;
use crate::config::SharedStartupState;
use access::Identity;
use fxserver_mumble::{crypt, protocol};
use protocol::*;

pub(super) use listener::{MixedListener, tls};

const MAX_TEMPORARY_CHANNELS: usize = 256;
const MAX_BANDWIDTH: u32 = 144_000;
const MAX_PENDING_PACKETS: usize = 4096;
const MAX_PENDING_AUDIO: usize = 96;

type QueuedPacket = (Packet, Option<OwnedSemaphorePermit>);

#[derive(Clone, Default)]
pub(crate) struct Voice {
    state: Arc<Mutex<State>>,
    settings: Option<SharedStartupState>,
}

#[derive(Default)]
struct State {
    channels: BTreeMap<u32, Channel>,
    players: BTreeMap<u32, Member>,
    udp_routes: HashMap<SocketAddr, u32>,
    addresses: BTreeSet<(IpAddr, u32)>,
    connections: HashMap<IpAddr, usize>,
    bans: Vec<Ban>,
    next_channel: u32,
    next_session: u32,
}

struct Channel {
    name: String,
    temporary: bool,
}

struct Member {
    identity: Identity,
    admin: bool,
    media: udp::Media,
    session: u32,
    name: String,
    channel: u32,
    mute: bool,
    deaf: bool,
    self_mute: bool,
    self_deaf: bool,
    plugin_context: Option<Vec<u8>>,
    listeners: BTreeSet<u32>,
    targets: BTreeMap<u8, routing::Whisper>,
    outgoing: mpsc::Sender<QueuedPacket>,
    audio_slots: Arc<Semaphore>,
    closing: watch::Sender<bool>,
}

struct Connection {
    lease: Lease,
    outgoing: mpsc::Receiver<QueuedPacket>,
    closing: watch::Receiver<bool>,
    welcome: Vec<Packet>,
}

struct Lease {
    voice: Voice,
    player: u32,
    session: u32,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.voice.state();
        if state
            .players
            .get(&self.player)
            .is_some_and(|member| member.session == self.session)
        {
            state.remove(self.player);
        }
    }
}

impl Voice {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn create_channel(&self, id: i32) {
        if id != 0 {
            self.state()
                .create_channel(format!("Game Channel {id}"), false);
        }
    }

    pub(crate) fn player_muted(&self, player: i32) -> bool {
        u16::try_from(player)
            .ok()
            .and_then(|id| {
                self.state()
                    .players
                    .get(&u32::from(id))
                    .map(|member| member.identity.active() && member.mute)
            })
            .unwrap_or(false)
    }

    pub(crate) fn set_player_muted(&self, player: i32, muted: bool) {
        let Ok(player) = u16::try_from(player) else {
            return;
        };
        let mut state = self.state();
        let Some(member) = state.players.get_mut(&u32::from(player)) else {
            return;
        };
        if !member.identity.active() || member.mute == muted {
            return;
        }
        member.mute = muted;
        let update = encode(
            USER_STATE,
            UserState {
                session: Some(member.session),
                mute: Some(muted),
                ..Default::default()
            },
        );
        state.broadcast(&update);
    }

    fn connect(
        &self,
        identity: Identity,
        name: String,
        ip: IpAddr,
        admin: bool,
    ) -> Result<Connection, Reject> {
        if !identity.active() {
            return Err(invalid_player());
        }
        let mut keys = [[0u8; 16]; 3];
        getrandom::fill(keys.as_flattened_mut()).map_err(|_| Reject {
            kind: 0,
            reason: "Voice could not initialize".into(),
        })?;
        let mut state = self.state();
        let session = state.next_session.checked_add(1).ok_or_else(|| Reject {
            kind: 6,
            reason: "Voice sessions exhausted".into(),
        })?;
        let player = identity.key(session);
        if let Some(previous) = state.players.get(&player) {
            if previous.identity.active() {
                return Err(Reject {
                    kind: 5,
                    reason: "Player already has a voice connection".into(),
                });
            }
            state.remove(player);
        }
        state.next_session = session;
        let (send, outgoing) = mpsc::channel(MAX_PENDING_PACKETS);
        let (close, closing) = watch::channel(false);
        let mut welcome = vec![
            encode(
                CRYPT_SETUP,
                CryptSetup {
                    key: keys[0].to_vec(),
                    client_nonce: keys[1].to_vec(),
                    server_nonce: keys[2].to_vec(),
                },
            ),
            encode(
                CODEC_VERSION,
                CodecVersion {
                    alpha: 0,
                    beta: 0,
                    prefer_alpha: false,
                    opus: Some(true),
                },
            ),
            channel_packet(0, "Root", false),
        ];
        welcome.extend(
            state
                .channels
                .iter()
                .map(|(&id, channel)| channel_packet(id, &channel.name, channel.temporary)),
        );
        welcome.extend(
            state
                .players
                .values()
                .filter(|member| member.identity.active())
                .map(Member::state_packet),
        );
        let member = Member {
            media: udp::Media::new(ip, keys),
            identity,
            admin,
            session,
            name,
            channel: 0,
            mute: false,
            deaf: false,
            self_mute: false,
            self_deaf: false,
            plugin_context: None,
            listeners: BTreeSet::new(),
            targets: BTreeMap::new(),
            outgoing: send,
            audio_slots: Arc::new(Semaphore::new(MAX_PENDING_AUDIO)),
            closing: close,
        };
        let joined = member.state_packet();
        state.broadcast(&joined);
        welcome.push(joined);
        welcome.push(encode(
            SERVER_SYNC,
            ServerSync {
                session,
                max_bandwidth: MAX_BANDWIDTH,
            },
        ));
        state.addresses.insert((ip.to_canonical(), player));
        state.players.insert(player, member);
        Ok(Connection {
            lease: Lease {
                voice: self.clone(),
                player,
                session,
            },
            outgoing,
            closing,
            welcome,
        })
    }
}

impl Lease {
    fn active(&self) -> bool {
        self.voice
            .state()
            .players
            .get(&self.player)
            .is_some_and(|member| member.session == self.session && member.identity.active())
    }

    fn update(&self, mut update: UserState) {
        if update
            .session
            .is_some_and(|session| session != self.session)
        {
            self.administer(update);
            return;
        }
        let mut state = self.voice.state();
        let State {
            channels, players, ..
        } = &mut *state;
        let most_changes = channels.len().max(MAX_TEMPORARY_CHANNELS) + 1;
        if update.listening_channel_add.len() > most_changes
            || update.listening_channel_remove.len() > most_changes
        {
            return;
        }
        let channel_exists = |id: &u32| *id == 0 || channels.contains_key(id);
        let Some(member) = players.get_mut(&self.player) else {
            return;
        };
        if member.session != self.session || !member.identity.active() {
            return;
        }
        if let Some(deaf) = update.self_deaf {
            member.self_deaf = deaf;
            if deaf {
                update.self_mute = Some(true);
            }
        }
        if let Some(mute) = update.self_mute {
            member.self_mute = mute;
            if !mute {
                member.self_deaf = false;
                update.self_deaf = Some(false);
            }
        }
        let old_channel = member.channel;
        if let Some(channel) = update.channel_id {
            if !channel_exists(&channel) {
                return;
            }
            member.channel = channel;
            if member.listeners.contains(&channel) {
                update.listening_channel_remove.push(channel);
            }
        }
        member.listeners.extend(
            update
                .listening_channel_add
                .iter()
                .copied()
                .filter(channel_exists),
        );
        for channel in &update.listening_channel_remove {
            member.listeners.remove(channel);
        }
        if let Some(mut context) = update.plugin_context.take() {
            if let Some(end) = context.iter().position(|byte| *byte == 0) {
                context.truncate(end);
            }
            member.plugin_context = Some(context);
        } else {
            update.session = Some(self.session);
            update.actor = Some(self.session);
            update.name = None;
            update.mute = None;
            update.deaf = None;
            state.broadcast(&encode(USER_STATE, update));
        }
        state.remove_empty_channel(old_channel);
    }

    fn temporary_channel(&self, request: ChannelState) {
        let name = request.name;
        if request.channel_id.is_some()
            || request.parent != Some(0)
            || request.temporary != Some(true)
            || !name
                .strip_prefix("Game Channel ")
                .and_then(|id| id.parse::<i32>().ok())
                .is_some_and(|id| id != 0)
        {
            return;
        }
        if !self.active() {
            return;
        }
        let channel = self.voice.state().create_channel(name, true);
        if let Some(channel) = channel {
            self.update(UserState {
                channel_id: Some(channel),
                ..Default::default()
            });
            self.voice.state().remove_empty_channel(channel);
        }
    }

    fn audio(&self, data: &[u8]) {
        let mut state = self.voice.state();
        let Some(sender) = state.players.get_mut(&self.player) else {
            return;
        };
        if sender.session == self.session && sender.media.allow_audio(data.len()) {
            if let Some(remote) = sender.media.take_route() {
                state.udp_routes.remove(&remote);
            }
            state.audio(self.player, self.session, data);
        }
    }
}

impl State {
    fn broadcast(&self, packet: &Packet) {
        for member in self.players.values() {
            if !member.identity.active() {
                continue;
            }
            if member
                .outgoing
                .try_send((Arc::clone(packet), None))
                .is_err()
            {
                member.closing.send_replace(true);
            }
        }
    }

    fn create_channel(&mut self, name: String, temporary: bool) -> Option<u32> {
        if let Some((&id, _)) = self
            .channels
            .iter()
            .find(|(_, channel)| channel.name == name)
        {
            return Some(id);
        }
        let temporary_channels = || self.channels.values().filter(|channel| channel.temporary);
        if temporary && temporary_channels().count() >= MAX_TEMPORARY_CHANNELS {
            return None;
        }
        self.next_channel = self.next_channel.checked_add(1)?;
        let id = self.next_channel;
        self.broadcast(&channel_packet(id, &name, temporary));
        self.channels.insert(id, Channel { name, temporary });
        Some(id)
    }

    fn remove(&mut self, player: u32) {
        if let Some(mut member) = self.players.remove(&player) {
            self.addresses.remove(&(member.media.ip, player));
            if let Some(remote) = member.media.take_route() {
                self.udp_routes.remove(&remote);
            }
            member.closing.send_replace(true);
            for other in self.players.values_mut() {
                for target in other.targets.values_mut() {
                    target.sessions.remove(&member.session);
                }
            }
            self.broadcast(&encode(
                USER_REMOVE,
                UserRemove {
                    session: member.session,
                    ..Default::default()
                },
            ));
            self.remove_empty_channel(member.channel);
        }
    }

    fn remove_empty_channel(&mut self, id: u32) {
        if self
            .channels
            .get(&id)
            .is_some_and(|channel| channel.temporary)
            && !self.players.values().any(|member| member.channel == id)
        {
            self.channels.remove(&id);
            for member in self.players.values_mut() {
                member.listeners.remove(&id);
                for target in member.targets.values_mut() {
                    target.channels.remove(&id);
                }
            }
            self.broadcast(&encode(CHANNEL_REMOVE, ChannelRemove { channel_id: id }));
        }
    }
}

impl Member {
    fn send_audio(&self, packet: Packet) {
        if let Ok(slot) = self.audio_slots.clone().try_acquire_owned() {
            let _ = self.outgoing.try_send((packet, Some(slot)));
        }
    }

    fn state_packet(&self) -> Packet {
        encode(USER_STATE, self.user_state())
    }

    fn user_state(&self) -> UserState {
        UserState {
            session: Some(self.session),
            name: Some(self.name.clone()),
            channel_id: Some(self.channel),
            mute: Some(self.mute),
            deaf: self.deaf.then_some(true),
            self_mute: Some(self.self_mute),
            self_deaf: Some(self.self_deaf),
            listening_channel_add: self.listeners.iter().copied().collect(),
            ..Default::default()
        }
    }
}

fn channel_packet(id: u32, name: &str, temporary: bool) -> Packet {
    encode(
        CHANNEL_STATE,
        ChannelState {
            channel_id: Some(id),
            parent: (id != 0).then_some(0),
            name: name.into(),
            temporary: Some(temporary),
        },
    )
}

fn invalid_player() -> Reject {
    Reject {
        kind: 2,
        reason: "Voice requires a matching admitted game player".into(),
    }
}
