mod listener;
mod routing;
mod udp;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
};

use tokio::sync::{mpsc, watch};

use super::PlayerSnapshot;
use fxserver_mumble::{crypt, protocol};
use protocol::*;

pub(super) use listener::{MixedListener, tls};

const MAX_CHANNELS: usize = 256;
const MAX_BANDWIDTH: u32 = 144_000;
const MAX_PENDING_PACKETS: usize = 96;

#[derive(Clone, Default)]
pub(crate) struct Voice(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    channels: BTreeMap<u32, Channel>,
    players: BTreeMap<u16, Member>,
    udp_routes: HashMap<SocketAddr, u16>,
    next_channel: u32,
    next_session: u32,
}

struct Channel {
    name: String,
    temporary: bool,
}

struct Member {
    identity: PlayerSnapshot,
    media: udp::Media,
    session: u32,
    name: String,
    channel: u32,
    mute: bool,
    self_mute: bool,
    self_deaf: bool,
    plugin_context: Option<Vec<u8>>,
    listeners: BTreeSet<u32>,
    targets: BTreeMap<u8, routing::Whisper>,
    outgoing: mpsc::Sender<Packet>,
    closing: watch::Sender<bool>,
}

struct Connection {
    lease: Lease,
    outgoing: mpsc::Receiver<Packet>,
    closing: watch::Receiver<bool>,
    welcome: Vec<Packet>,
}

struct Lease {
    voice: Voice,
    player: u16,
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
        self.0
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
                    .get(&id)
                    .map(|member| member.identity.id().is_some() && member.mute)
            })
            .unwrap_or(false)
    }

    pub(crate) fn set_player_muted(&self, player: i32, muted: bool) {
        let Ok(player) = u16::try_from(player) else {
            return;
        };
        let mut state = self.state();
        let Some(member) = state.players.get_mut(&player) else {
            return;
        };
        if member.identity.id().is_none() || member.mute == muted {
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
        identity: PlayerSnapshot,
        name: String,
        ip: IpAddr,
    ) -> Result<Connection, Reject> {
        let Some(player) = identity.id() else {
            return Err(invalid_player());
        };
        let mut keys = [[0u8; 16]; 3];
        getrandom::fill(keys.as_flattened_mut()).map_err(|_| Reject {
            kind: 0,
            reason: "Voice could not initialize".into(),
        })?;
        let mut state = self.state();
        if let Some(previous) = state.players.get(&player) {
            if previous.identity.id().is_some() {
                return Err(Reject {
                    kind: 5,
                    reason: "Player already has a voice connection".into(),
                });
            }
            state.remove(player);
        }
        state.next_session = state.next_session.checked_add(1).ok_or_else(|| Reject {
            kind: 6,
            reason: "Voice sessions exhausted".into(),
        })?;
        let session = state.next_session;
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
                .filter(|member| member.identity.id().is_some())
                .map(Member::state_packet),
        );
        let member = Member {
            media: udp::Media::new(ip, keys),
            identity,
            session,
            name,
            channel: 0,
            mute: false,
            self_mute: false,
            self_deaf: false,
            plugin_context: None,
            listeners: BTreeSet::new(),
            targets: BTreeMap::new(),
            outgoing: send,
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
            .is_some_and(|member| member.session == self.session && member.identity.id().is_some())
    }

    fn update(&self, mut update: UserState) {
        if update
            .session
            .is_some_and(|session| session != self.session)
        {
            return;
        }
        if update.listening_channel_add.len() > MAX_CHANNELS + 1
            || update.listening_channel_remove.len() > MAX_CHANNELS + 1
        {
            return;
        }
        let mut state = self.voice.state();
        let State {
            channels, players, ..
        } = &mut *state;
        let channel_exists = |id: &u32| *id == 0 || channels.contains_key(id);
        let Some(member) = players.get_mut(&self.player) else {
            return;
        };
        if member.session != self.session || member.identity.id().is_none() {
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
            if member.identity.id().is_none() {
                continue;
            }
            if member.outgoing.try_send(Arc::clone(packet)).is_err() {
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
        if self.channels.len() >= MAX_CHANNELS {
            return None;
        }
        self.next_channel = self.next_channel.checked_add(1)?;
        let id = self.next_channel;
        self.broadcast(&channel_packet(id, &name, temporary));
        self.channels.insert(id, Channel { name, temporary });
        Some(id)
    }

    fn remove(&mut self, player: u16) {
        if let Some(mut member) = self.players.remove(&player) {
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
    fn state_packet(&self) -> Packet {
        encode(USER_STATE, self.user_state())
    }

    fn user_state(&self) -> UserState {
        UserState {
            session: Some(self.session),
            name: Some(self.name.clone()),
            channel_id: Some(self.channel),
            mute: Some(self.mute),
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

#[cfg(test)]
#[tokio::test]
#[ignore = "release performance probe"]
async fn p2_profile_bound_udp() {
    use super::sessions::Sessions;
    use tokio::net::UdpSocket;

    let voice = Voice::default();
    let sessions = Sessions::new(64);
    let sockets: Arc<[UdpSocket]> = Arc::new([UdpSocket::bind("127.0.0.1:0").await.unwrap()]);
    let mut connections = Vec::new();
    for n in 1..=64 {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 40000 + n));
        let name = format!("Player {n}");
        let token = sessions.admit(addr.ip(), n.into(), name.clone()).unwrap();
        let (id, _) = sessions.connect(addr, &n.to_string(), &token).unwrap();
        let member = voice
            .connect(sessions.connected_snapshot(id).unwrap(), name, addr.ip())
            .unwrap();
        let setup = CryptSetup::decode(&member.welcome[0][6..]).unwrap();
        let mut client = crypt::Crypt::new(
            setup.key.try_into().unwrap(),
            setup.client_nonce.try_into().unwrap(),
            setup.server_nonce.try_into().unwrap(),
        );
        assert!(voice.datagram(&sockets, 0, addr, &client.seal(&[0; 16])));
        connections.push((addr, member, client));
    }
    crate::performance::measure("udp_routes", 101, |_| {
        for (addr, _, client) in &mut connections {
            assert!(voice.datagram(&sockets, 0, *addr, &client.seal(&[0; 16])));
        }
        connections.last().unwrap().1.lease.received_udp().into()
    });
    for (_, member, _) in connections {
        assert_eq!(member.lease.received_udp(), 105);
    }
}

#[cfg(test)]
mod invalid_channel_probe;
