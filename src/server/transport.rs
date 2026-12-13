mod blips;
use blips::BlipPackets;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{self, ErrorKind},
    net::SocketAddr,
    sync::Arc,
    task::Poll,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use rusty_enet::{
    Address, EventNoRef, Host, HostSettings, MTU_MAX, Packet, PacketReceived, Peer, PeerID, Socket,
};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval},
};

use super::{
    discovery::Discovery,
    latent_events::{
        LatentPeer, Receive as LatentReceive, Version as LatentVersion, outgoing_payload,
    },
    onesync::{
        ARRAY_UPDATE_MESSAGE, GAME_EVENT_MESSAGE, OneSync, RpcTarget, control, pistol,
        state_bags::{SentBags, ingress as state_bag_ingress},
    },
    script_events::{
        BlipOperation, BlipRpc, ClientEvent, EntityRpc, EventBudget, EventLimits, GameEventBudget,
        GameEventRelay, GameEvents, IncomingEvent, MAX_BLIP_ENTRIES, PlayerDrop,
        ResourceEventDecision, ServerEvent, split_client_event,
    },
    sessions::{ConnectedPlayer, PeerStatistics, PlayerSnapshot, PlayerUpdate, Sessions},
};
use crate::{
    SERVER_START,
    config::{SharedStartupState, StartupState},
    hash::rage_hash,
    scripting::CommandRequest,
};

const TRANSPORT_TRACE: &str = "FXSERVER_RUST_LOG_TRANSPORT";
const GAME_CHANNEL: u8 = 0;
const DATA_CHANNEL: u8 = 1;
const HANDSHAKE: u32 = 1;
const OOB_PREFIX: &[u8] = &[0xff; 4];
const PEER_TIMEOUT: Duration = Duration::from_secs(30);
const HOST_WAIT_TIMEOUT: Duration = Duration::from_secs(90);
const FRAME_INTERVAL: Duration = Duration::from_secs(1);
const SERVICE_INTERVAL: Duration = Duration::from_millis(20);
const SERVICE_BUDGET: usize = 64;
const MAX_DEFERRED_ENTITY_RPCS: usize = 256;
const CLIENT_DROP_RESOURCE: &str = "__cfx_internal:client";
const SERVER_DROP_RESOURCE: &str = "__cfx_internal:server";
const ENET_HEADER_PEER_MASK: u16 = 0x0fff;
const ENET_INITIAL_HEADER: u16 = 0x8fff;
const ENET_CONNECT_COMMAND: u8 = 0x82;
const ENET_CONNECT_LENGTH: usize = 48;

fn peer_statistics<S: Socket>(peer: &Peer<S>) -> PeerStatistics {
    PeerStatistics([
        peer.packet_loss(),
        peer.packet_loss_variance(),
        peer.packet_loss_epoch(),
        peer.round_trip_time().as_millis() as u32,
        peer.round_trip_time_variance().as_millis() as u32,
        peer.last_round_trip_time(),
        peer.last_round_trip_time_variance(),
        peer.packet_throttle_epoch(),
    ])
}

pub(super) struct Transport {
    sessions: Sessions,
    onesync: Option<OneSync>,
    script_events: Option<GameEvents>,
    commands: Option<mpsc::Sender<CommandRequest>>,
    command_output: Option<mpsc::Receiver<(PlayerSnapshot, String)>>,
    convars: Option<ReplicatedConvars>,
}

impl Transport {
    pub(super) fn new(sessions: Sessions) -> Self {
        Self {
            sessions,
            onesync: None,
            script_events: None,
            commands: None,
            command_output: None,
            convars: None,
        }
    }

    pub(super) fn with_onesync(mut self, onesync: Option<OneSync>) -> Self {
        self.onesync = onesync;
        self
    }

    pub(super) fn with_script_events(mut self, events: Option<GameEvents>) -> Self {
        self.script_events = events;
        self
    }

    pub(super) fn with_commands(
        mut self,
        commands: mpsc::Sender<CommandRequest>,
        output: mpsc::Receiver<(PlayerSnapshot, String)>,
    ) -> Self {
        self.commands = Some(commands);
        self.command_output = Some(output);
        self
    }

    pub(super) fn with_convars(mut self, state: SharedStartupState) -> Self {
        self.convars = Some(ReplicatedConvars {
            state,
            revision: 0,
            sent_values: BTreeMap::new(),
        });
        self
    }

    #[cfg(test)]
    pub(super) async fn run(self, socket: UdpSocket, discovery: Discovery) -> Result<()> {
        let (_shutdown, receiver) = watch::channel(None);
        self.run_many(vec![socket], discovery, receiver).await
    }

    pub(super) async fn run_many(
        mut self,
        sockets: Vec<UdpSocket>,
        discovery: Discovery,
        mut shutdown: watch::Receiver<Option<String>>,
    ) -> Result<()> {
        let sockets: Arc<[UdpSocket]> = sockets.into();
        let metrics = self
            .convars
            .as_ref()
            .map(|convars| StartupState::read(&convars.state).metrics.clone());
        let mut game = GameHost::new(
            Arc::clone(&sockets),
            discovery,
            self.sessions,
            self.onesync,
            self.script_events,
            self.commands,
            self.convars,
        )?;
        let mut tick = interval(SERVICE_INTERVAL);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            crate::watchdog::check_in();
            tokio::select! {
                _ = tick.tick() => game.update_peers(metrics.as_ref()),
                event = game.next_server_event() => {
                    if let Some(event) = event {
                        game.update_player_administration();
                        game.send_server_event(event);
                    } else {
                        game.script_events = None;
                    }
                }
                result = std::future::poll_fn(|context| {
                    for socket in sockets.iter() {
                        if let Poll::Ready(result) = socket.poll_recv_ready(context) {
                            return Poll::Ready(result);
                        }
                    }
                    Poll::Pending
                }) => result.context("cannot wait on game UDP socket")?,
                _ = shutdown.changed() => {
                    let reason = shutdown.borrow().clone();
                    if let Some(reason) = reason {
                        game.update_player_administration();
                        game.shutdown(&reason).await;
                    }
                    return Ok(());
                }
            }
            game.service()?;
            if let Some(output) = self.command_output.as_mut() {
                for _ in 0..SERVICE_BUDGET {
                    let Ok((player, text)) = output.try_recv() else {
                        break;
                    };
                    game.send_command_print(&player, &text);
                }
                game.host.flush();
            }
        }
    }
}

struct GameHost {
    host: Host<GameSocket>,
    peers: HashMap<PeerID, GamePeer>,
    sessions: Sessions,
    onesync: Option<OneSync>,
    script_events: Option<GameEvents>,
    reliable_limits: Option<EventLimits>,
    host_player: Option<HostPlayer>,
    waiting_order: VecDeque<PeerID>,
    pending_drops: VecDeque<PlayerDrop>,
    deferred_entity_rpcs: VecDeque<EntityRpc>,
    blip_replays: BTreeMap<u32, BlipReplay>,
    pending_blips: BTreeMap<u32, i32>,
    commands: Option<mpsc::Sender<CommandRequest>>,
    convars: Option<ReplicatedConvars>,
    trace_enabled: bool,
    next_latent_event: u64,
    latent_cursor: usize,
    last_latent_tick: Instant,
}

#[derive(Default)]
struct BlipReplay {
    creation: Option<BlipPackets>,
    sprite: Option<BlipPackets>,
}

struct ReplicatedConvars {
    state: SharedStartupState,
    revision: u64,
    sent_values: BTreeMap<String, String>,
}

impl ReplicatedConvars {
    fn changes(&mut self) -> Option<Packet> {
        let state = StartupState::read(&self.state);
        let revision = state.replication_revision();
        if self.revision == revision {
            return None;
        }
        let values = state.replicated_convars();
        drop(state);
        self.revision = revision;
        let changes: BTreeMap<_, _> = values
            .iter()
            .filter(|&(name, value)| self.sent_values.get(name) != Some(value))
            .collect();
        let packet = (!changes.is_empty()).then(|| convar_packet(&changes));
        self.sent_values = values;
        packet
    }
}

struct GamePeer {
    address: SocketAddr,
    endpoint: usize,
    token_hash: u32,
    player: Option<Player>,
    waiting: Option<WaitingConnection>,
    last_packet: Instant,
    last_frame: Instant,
    last_pistol_impact: Option<Instant>,
    script_budget: EventBudget,
    latent_script_budget: EventBudget,
    latent: LatentPeer,
    managed_blips: bool,
    game_event_budget: GameEventBudget,
    sent_bags: SentBags,
    state_bag_budget: state_bag_ingress::PeerBudget,
    routes: RouteStats,
    command_budget: CommandBudget,
}

struct CommandBudget {
    count: f64,
    bytes: f64,
    updated: Instant,
}

impl CommandBudget {
    fn new() -> Self {
        Self {
            count: 14.0,
            bytes: 8192.0,
            updated: Instant::now(),
        }
    }

    fn consume(&mut self, length: usize) -> bool {
        let now = Instant::now();
        let elapsed = now.duration_since(self.updated).as_secs_f64();
        self.updated = now;
        self.count = (self.count + elapsed * 7.0).min(14.0);
        self.bytes = (self.bytes + elapsed * 1024.0).min(8192.0);
        if self.count < 1.0 || self.bytes < length as f64 {
            return false;
        }
        self.count -= 1.0;
        self.bytes -= length as f64;
        true
    }
}

struct WaitingConnection {
    guid: String,
    token: String,
    started: Instant,
}

struct Player {
    id: u16,
    identity: PlayerSnapshot,
    name: String,
    slot: Option<u16>,
}

#[derive(Default)]
struct RouteStats {
    received: u64,
    forwarded: u64,
    forwarded_bytes: u64,
}

impl RouteStats {
    fn record(&mut self, forwarded: Option<(u16, usize)>) -> Option<u16> {
        self.received = self.received.saturating_add(1);
        let (destination, bytes) = forwarded?;
        self.forwarded = self.forwarded.saturating_add(1);
        self.forwarded_bytes = self.forwarded_bytes.saturating_add(bytes as u64);
        (self.forwarded == 1).then_some(destination)
    }
}

struct HostPlayer {
    peer: PeerID,
    net_id: u16,
    net_base: u32,
}

impl GameHost {
    fn new(
        sockets: Arc<[UdpSocket]>,
        discovery: Discovery,
        sessions: Sessions,
        onesync: Option<OneSync>,
        script_events: Option<GameEvents>,
        commands: Option<mpsc::Sender<CommandRequest>>,
        convars: Option<ReplicatedConvars>,
    ) -> Result<Self> {
        let host = Host::new(
            GameSocket {
                sockets,
                next_socket: 0,
                discovery,
                sessions: sessions.clone(),
                incoming: vec![0; 65_536],
                receive_budget: 0,
            },
            HostSettings {
                peer_limit: usize::from(sessions.capacity()).max(64),
                channel_limit: 2,
                time: Box::new(|| SERVER_START.elapsed()),
                ..HostSettings::default()
            },
        )
        .context("could not initialize ENet game transport")?;
        Ok(Self {
            host,
            peers: HashMap::new(),
            sessions,
            onesync,
            script_events,
            reliable_limits: None,
            host_player: None,
            waiting_order: VecDeque::new(),
            pending_drops: VecDeque::new(),
            deferred_entity_rpcs: VecDeque::new(),
            blip_replays: BTreeMap::new(),
            pending_blips: BTreeMap::new(),
            commands,
            convars,
            trace_enabled: std::env::var(TRANSPORT_TRACE).is_ok_and(|value| value == "1"),
            next_latent_event: 0,
            latent_cursor: 0,
            last_latent_tick: Instant::now(),
        })
    }

    fn service(&mut self) -> Result<()> {
        self.host.socket_mut().receive_budget = SERVICE_BUDGET;
        self.update_player_administration();
        for _ in 0..SERVICE_BUDGET {
            let Some(event) = self.host.service().context("ENet game transport failed")? else {
                break;
            };
            match event.no_ref() {
                EventNoRef::Connect { peer, data } => {
                    let Some(address) = self.host.peer(peer).address() else {
                        continue;
                    };
                    self.peers.insert(
                        peer,
                        GamePeer {
                            address: address.remote,
                            endpoint: address.endpoint,
                            token_hash: data,
                            player: None,
                            waiting: None,
                            last_packet: Instant::now(),
                            last_frame: Instant::now(),
                            last_pistol_impact: None,
                            script_budget: EventBudget::default(),
                            latent_script_budget: EventBudget::default(),
                            latent: LatentPeer::default(),
                            managed_blips: false,
                            game_event_budget: GameEventBudget::default(),
                            sent_bags: SentBags::default(),
                            state_bag_budget: state_bag_ingress::PeerBudget::default(),
                            routes: RouteStats::default(),
                            command_budget: CommandBudget::new(),
                        },
                    );
                }
                EventNoRef::Disconnect { peer, .. } => {
                    self.remove(peer, "Disconnected.", CLIENT_DROP_RESOURCE, 2)
                }
                EventNoRef::Receive {
                    peer,
                    channel_id,
                    packet,
                } => self.receive(peer, channel_id, &packet),
            }
        }
        self.flush_player_drops();
        self.release_waiters();
        Ok(())
    }

    fn receive(&mut self, peer: PeerID, channel: u8, packet: &Packet) {
        let Some((kind, body)) = read_message(packet.data()) else {
            return;
        };
        let Some(state) = self.peers.get_mut(&peer) else {
            return;
        };
        let Some(player) = &state.player else {
            if let Some(waiting) = &state.waiting {
                let quit = kind == packet_type("msgIQuit");
                if quit
                    || !self
                        .sessions
                        .validate_pending(state.address, &waiting.guid, &waiting.token)
                {
                    self.disconnect(peer);
                } else {
                    state.last_packet = Instant::now();
                }
            } else if kind == HANDSHAKE && channel == GAME_CHANNEL {
                self.queue_connect(peer, body);
            }
            return;
        };
        if !self.sessions.touch(state.address, player.id) {
            self.update_player_administration();
            self.disconnect(peer);
            return;
        }
        state.last_packet = Instant::now();
        let source = player.id;
        if kind == packet_type("msgIQuit") {
            let reason = body
                .strip_suffix(&[0])
                .filter(|reason| !reason.is_empty() && reason.len() <= 1024)
                .map(String::from_utf8_lossy)
                .unwrap_or("Dropped.".into());
            self.host.peer_mut(peer).disconnect_now(0);
            self.remove(peer, &reason, CLIENT_DROP_RESOURCE, 2);
        } else if kind == packet_type(pistol::SERVER_EVENT) {
            self.receive_server_event(peer, source, body);
        } else if kind == packet_type(LatentVersion::V2.message()) {
            self.receive_latent_event(peer, source, LatentVersion::V2, body);
        } else if kind == packet_type(LatentVersion::Legacy.message()) {
            self.receive_latent_event(peer, source, LatentVersion::Legacy, body);
        } else if kind == packet_type("msgServerCommand") {
            if channel == GAME_CHANNEL
                && let Some(command) = read_command(body)
                && state.command_budget.consume(command.len())
                && let Some(commands) = &self.commands
                && let Some(player) = self.sessions.connected_snapshot(source)
            {
                let _ = commands.try_send(CommandRequest::Player(player, command.to_owned()));
            }
        } else if self.onesync.is_some() {
            self.receive_onesync(peer, source, kind, body, packet.data());
        } else if kind == packet_type("msgIHost") {
            self.elect_host(peer, body);
        } else if kind == packet_type("msgRoute") {
            let forwarded = self.route(source, body);
            if self.trace_enabled
                && let Some(state) = self.peers.get_mut(&peer)
                && let Some(destination) = state.routes.record(forwarded)
            {
                eprintln!(
                    "FiveM legacy route first forwarded: source={source} destination={destination}"
                );
            }
        } else if kind == packet_type("msgTimeSyncReq") && body.len() == 8 {
            let time = SERVER_START.elapsed().as_millis() as u32;
            let response = message("msgTimeSync", &[body, &time.to_le_bytes()]);
            let _ = self.host.peer_mut(peer).send(DATA_CHANNEL, &response);
        }
    }

    fn send_command_print(&mut self, player: &PlayerSnapshot, text: &str) {
        let Some((id, _)) = self.sessions.command_principals(player) else {
            return;
        };
        let Some((&peer, _)) = self
            .peers
            .iter()
            .find(|(_, state)| state.player.as_ref().is_some_and(|player| player.id == id))
        else {
            return;
        };
        let args = rmp_serde::to_vec(&(text,)).expect("console output serializes to MessagePack");
        let event = client_event(b"__cfx_internal:serverPrint\0", &args);
        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &event);
    }

    fn receive_onesync(
        &mut self,
        peer: PeerID,
        source: u16,
        kind: u32,
        body: &[u8],
        packet: &[u8],
    ) {
        if kind == packet_type("msgRequestObjectIds") && body.is_empty() {
            let count = if self.onesync.as_ref().is_some_and(OneSync::big) {
                6
            } else {
                control::REQUEST_OBJECT_IDS
            };
            self.send_object_ids(peer, source, count);
        } else if kind == packet_type("msgTimeSyncReq") {
            if let Some(response) = control::time_sync(body, control::clock_millis() as u32) {
                let packet = message("msgTimeSync", &[&response]);
                let _ = self.host.peer_mut(peer).send(DATA_CHANNEL, &packet);
            }
        } else if kind == packet_type(GAME_EVENT_MESSAGE) {
            if self
                .peers
                .get_mut(&peer)
                .is_some_and(|state| state.game_event_budget.consume(Instant::now()))
            {
                self.route_game_event(source, body);
            } else {
                self.reject(peer, "Reliable netGameEvent overflow.");
            }
        } else if let Some(onesync) = &mut self.onesync {
            if kind == packet_type("msgRoute") {
                let Some((u16::MAX, payload)) = read_route(body) else {
                    return;
                };
                let previous_ped =
                    (!self.blip_replays.is_empty()).then(|| onesync.player_ped(source));
                if let Some(data) = onesync.route(source, payload) {
                    let _ = self
                        .host
                        .peer_mut(peer)
                        .send(DATA_CHANNEL, &Packet::unreliable(data));
                }
                if let Some(previous_ped) = previous_ped
                    && let Some(ped) = onesync.player_ped(source)
                    && previous_ped != Some(ped)
                {
                    self.replay_blips(peer);
                }
            } else if kind == packet_type("gameStateNAck") {
                onesync.nack(source, packet);
            } else if kind == packet_type("gameStateAck") {
                onesync.ack(source, packet);
            } else if kind == packet_type(ARRAY_UPDATE_MESSAGE) {
                onesync.receive_array_update(source, body);
            } else if (kind == packet_type(state_bag_ingress::LEGACY)
                || kind == packet_type(state_bag_ingress::V2))
                && let Some(state) = self.peers.get_mut(&peer)
                && let Some(slot) = state.player.as_ref().and_then(|player| player.slot)
            {
                let decision = onesync.receive_state_bag(
                    source,
                    slot,
                    &mut state.state_bag_budget,
                    kind == packet_type(state_bag_ingress::LEGACY),
                    body,
                );
                if decision == state_bag_ingress::PacketDecision::Disconnect {
                    self.reject(peer, "Reliable state bag packet overflow.");
                }
            }
        }
    }

    async fn next_server_event(&mut self) -> Option<ServerEvent> {
        match &mut self.script_events {
            Some(events) => events.outgoing.recv().await,
            None => std::future::pending().await,
        }
    }

    fn send_server_event(&mut self, event: ServerEvent) {
        let (target, packet) = match event {
            ServerEvent::RelayGame(event) => {
                self.relay_game_event(event);
                return;
            }
            ServerEvent::EntityRpc(rpc) => {
                self.send_entity_rpc(rpc);
                return;
            }

            ServerEvent::PlayerRpc {
                target,
                resource,
                operation,
            } => {
                let Some(target) = target.id() else {
                    return;
                };
                let body = operation.encode(resource, target);
                (Some(target), message("msgRpcNative", &[&body]))
            }
            ServerEvent::Resource {
                target,
                mut name,
                payload,
            } => {
                name.push(0);
                (target, client_event(&name, &payload))
            }
            ServerEvent::Latent {
                target,
                name,
                payload,
                bps,
            } => {
                self.queue_latent_event(target, &name, &payload, bps);
                return;
            }
            ServerEvent::Blip(rpc) => {
                self.send_blip(rpc);
                return;
            }
            ServerEvent::CreateEntity(rpc) => {
                (rpc.target, message("msgRpcNative", &[&rpc.encode()]))
            }
        };
        for (&peer, state) in &self.peers {
            if state
                .player
                .as_ref()
                .is_some_and(|player| target.is_none_or(|target| target == player.id))
            {
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
            }
        }
        self.host.flush();
    }

    fn send_entity_rpc(&mut self, rpc: EntityRpc) {
        let Some(target) = self
            .onesync
            .as_ref()
            .and_then(|sync| sync.rpc_target(rpc.handle))
        else {
            return;
        };
        let RpcTarget::Peer { owner, context } = target else {
            if self.deferred_entity_rpcs.len() < MAX_DEFERRED_ENTITY_RPCS {
                self.deferred_entity_rpcs.push_back(rpc);
            }
            return;
        };
        for (&peer, state) in &self.peers {
            if state
                .player
                .as_ref()
                .is_some_and(|player| player.id == owner)
            {
                let body = rpc.operation.encode(rpc.resource, context);
                let packet = message("msgRpcNative", &[&body]);
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
                self.host.flush();
                return;
            }
        }
    }

    fn receive_server_event(&mut self, peer: PeerID, source: u16, body: &[u8]) {
        let Some((name, payload)) = split_client_event(body) else {
            return;
        };
        let Some(state) = self.peers.get_mut(&peer) else {
            return;
        };
        let limits = self.reliable_limits.get_or_insert_with(|| {
            EventLimits::read(
                self.script_events
                    .as_ref()
                    .map(|events| StartupState::read(&events.state))
                    .as_deref(),
            )
        });
        let decision =
            state
                .script_budget
                .consume(Instant::now(), Some(name.len() + payload.len()), *limits);
        match decision {
            ResourceEventDecision::Accept => {}
            ResourceEventDecision::Throttle => return,
            ResourceEventDecision::Flood => {
                self.reject(peer, "Reliable network event overflow.");
                return;
            }
            ResourceEventDecision::ByteLimit => {
                let name = String::from_utf8_lossy(name);
                self.reject(
                    peer,
                    &format!("Reliable network event size overflow: {name}"),
                );
                return;
            }
        }
        if name == b"rust_blips:ready" {
            if !state.managed_blips && self.onesync.is_some() {
                state.managed_blips = true;
                self.replay_blips(peer);
            }
            return;
        }
        if name == b"rustPistol:impact" {
            self.route_pistol_impact(peer, source, body);
        }
        if let Some(events) = &self.script_events {
            let _ = events
                .incoming
                .try_send(IncomingEvent::Resource(ClientEvent {
                    source,
                    name: name.to_vec(),
                    payload: payload.to_vec(),
                }));
        }
    }

    fn latent_events_enabled(&self) -> bool {
        self.script_events
            .as_ref()
            .is_some_and(|events| StartupState::read(&events.state).latent_events_enabled())
    }

    fn queue_latent_event(&mut self, target: Option<u16>, name: &[u8], payload: &[u8], bps: i32) {
        if !self.latent_events_enabled() {
            return;
        }
        let id = self.next_latent_event;
        self.next_latent_event = id.wrapping_add(1);
        let bytes = outgoing_payload(name, payload);
        let now = Instant::now();
        for state in self.peers.values_mut() {
            if state
                .player
                .as_ref()
                .is_some_and(|player| target.is_none_or(|target| target == player.id))
            {
                state.latent.enqueue(id, Arc::clone(&bytes), bps, now);
            }
        }
    }

    fn receive_latent_event(
        &mut self,
        peer: PeerID,
        source: u16,
        version: LatentVersion,
        body: &[u8],
    ) {
        let (Some(events), Some(state)) = (&self.script_events, self.peers.get_mut(&peer)) else {
            return;
        };
        let settings = StartupState::read(&events.state);
        if !settings.latent_events_enabled() {
            return;
        }
        let now = Instant::now();
        match state.latent.receive(&settings, version, body, now) {
            LatentReceive::Ignored => {}
            LatentReceive::Overflow(reason) => {
                drop(settings);
                self.reject(peer, reason);
            }
            LatentReceive::Data { ack, complete } => {
                let _ = self.host.peer_mut(peer).send(DATA_CHANNEL, &ack);
                let Some((name, payload)) = complete else {
                    return;
                };
                let decision = state.latent_script_budget.consume(
                    now,
                    None,
                    EventLimits::read(Some(&settings)),
                );
                drop(settings);
                match decision {
                    ResourceEventDecision::Accept => {
                        let _ = events
                            .incoming
                            .try_send(IncomingEvent::Resource(ClientEvent {
                                source,
                                name,
                                payload,
                            }));
                    }
                    ResourceEventDecision::Flood => {
                        self.reject(peer, "Unreliable network event overflow.");
                    }
                    ResourceEventDecision::Throttle | ResourceEventDecision::ByteLimit => {}
                }
            }
        }
    }

    fn route_pistol_impact(&mut self, peer: PeerID, source: u16, body: &[u8]) {
        let Some([x, y, z]) = self
            .onesync
            .as_ref()
            .and_then(|sync| sync.pistol_impact(source, body))
        else {
            return;
        };
        let Some(sender) = self.peers.get_mut(&peer) else {
            return;
        };
        if sender
            .last_pistol_impact
            .is_some_and(|last| last.elapsed() < Duration::from_millis(60))
        {
            return;
        }
        sender.last_pistol_impact = Some(Instant::now());
        let args =
            rmp_serde::to_vec(&(source, x, y, z)).expect("pistol impact serializes to MessagePack");
        let packet = client_event(pistol::RENDER_EVENT, &args);
        for (&target, state) in &self.peers {
            if target != peer
                && state.player.as_ref().is_some_and(|player| {
                    self.onesync
                        .as_ref()
                        .is_some_and(|sync| sync.peers_share_bucket(source, player.id))
                })
            {
                let _ = self.host.peer_mut(target).send(GAME_CHANNEL, &packet);
            }
        }
        if self.trace_enabled {
            eprintln!("OneSync pistol impact: shooter={source} point={x:.4},{y:.4},{z:.4}");
        }
    }

    fn route_game_event(&mut self, source: u16, body: &[u8]) {
        let Some(onesync) = &mut self.onesync else {
            return;
        };
        let Some(event) = onesync.read_game_event(source, body) else {
            return;
        };
        let config = self
            .script_events
            .as_ref()
            .map(|events| StartupState::read(&events.state));
        if !event.enabled(config.as_deref()) || !onesync.allows_scene_event(source, &event) {
            return;
        }
        let Some(sender) = self.sessions.connected_snapshot(source) else {
            return;
        };
        let targets = self
            .peers
            .values()
            .filter_map(|state| {
                let recipient = state.player.as_ref()?.id;
                if !onesync.can_route_game_event(source, recipient, &event, config.as_deref()) {
                    return None;
                }
                self.sessions.connected_snapshot(recipient)
            })
            .collect();
        drop(config);
        let relay = GameEventRelay {
            source: sender,
            targets,
            name: event.name,
            event: event.event().to_vec(),
        };
        if let Some(events) = &self.script_events
            && let Some((name, arguments)) = event.lua_callback(source)
        {
            let _ = events.incoming.try_send(IncomingEvent::Game {
                name,
                arguments,
                relay,
            });
        } else {
            self.relay_game_event(relay);
        }
    }

    fn relay_game_event(&mut self, event: GameEventRelay) {
        let Some(onesync) = &self.onesync else { return };
        let Some(source) = event.source.id() else {
            return;
        };
        if event.targets.is_empty() {
            return;
        }
        let packet = message(GAME_EVENT_MESSAGE, &[&source.to_le_bytes(), &event.event]);
        for (&peer, state) in &self.peers {
            let Some(target) = state.player.as_ref().map(|player| player.id) else {
                continue;
            };
            if event
                .targets
                .iter()
                .any(|snapshot| snapshot.id() == Some(target))
                && onesync.game_event_in_scope(source, target)
                && self.host.peer_mut(peer).send(DATA_CHANNEL, &packet).is_ok()
                && self.trace_enabled
            {
                eprintln!(
                    "OneSync game event: {} sender={source} target={target}",
                    event.name
                );
            }
        }
    }

    fn send_object_ids(&mut self, peer: PeerID, player: u16, count: usize) {
        if let Some(onesync) = &mut self.onesync {
            let ids = onesync.grant(player, count);
            let packet = message("msgObjectIds", &[&ids]);
            let _ = self.host.peer_mut(peer).send(DATA_CHANNEL, &packet);
        }
    }

    fn route(&mut self, source: u16, body: &[u8]) -> Option<(u16, usize)> {
        let (destination, payload) = read_route(body)?;
        if destination == source {
            return None;
        }
        let (&recipient, _) = self.peers.iter().find(|(_, state)| {
            state
                .player
                .as_ref()
                .is_some_and(|player| player.id == destination)
        })?;

        let mut data = Vec::with_capacity(8 + payload.len());
        data.extend_from_slice(&packet_type("msgRoute").to_le_bytes());
        data.extend_from_slice(&source.to_le_bytes());
        data.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        data.extend_from_slice(payload);
        self.host
            .peer_mut(recipient)
            .send(DATA_CHANNEL, &Packet::unreliable(data))
            .ok()?;
        Some((destination, payload.len()))
    }

    fn queue_connect(&mut self, peer: PeerID, body: &[u8]) {
        let Some(state) = self.peers.get(&peer) else {
            return;
        };
        let address = state.address;
        let hash = state.token_hash;
        let accepted = connect_fields(body).filter(|(guid, token)| {
            token_hash(token) == hash
                && !self.peers.values().any(|other| {
                    (other.address == address && other.player.is_some())
                        || other.waiting.as_ref().is_some_and(|waiting| {
                            waiting.token == *token || other.address == address
                        })
                })
                && self.sessions.validate_pending(address, guid, token)
        });
        let Some((guid, token)) = accepted else {
            self.reject(peer, "Invalid connection token received.");
            return;
        };
        let now = Instant::now();
        let state = self.peers.get_mut(&peer).expect("peer was checked above");
        state.waiting = Some(WaitingConnection {
            guid,
            token,
            started: now,
        });
        state.last_packet = now;
        self.waiting_order.push_back(peer);

        let connection = self.host.peer_mut(peer);
        connection.set_throttle(1000, 32, 0);
        connection.set_timeout(10_000_000, 10_000_000, 30_000);
    }

    fn release_waiters(&mut self) {
        while self.onesync.is_some()
            || self.host_player.is_some()
            || !self.peers.values().any(|state| state.player.is_some())
        {
            let Some(&peer) = self.waiting_order.front() else {
                return;
            };
            let join = match &self.script_events {
                Some(events) => match events.incoming.clone().try_reserve_owned() {
                    Ok(permit) => Some(permit),
                    Err(mpsc::error::TrySendError::Full(_)) => return,
                    Err(mpsc::error::TrySendError::Closed(_)) => None,
                },
                None => None,
            };
            self.waiting_order.pop_front();
            self.activate(peer, join);
        }
    }

    fn activate(&mut self, peer: PeerID, join: Option<mpsc::OwnedPermit<IncomingEvent>>) {
        let Some(state) = self.peers.get_mut(&peer) else {
            return;
        };
        let Some(waiting) = state.waiting.take() else {
            return;
        };
        let Some(ConnectedPlayer {
            identity,
            slot_index,
            name,
            previous,
        }) = self.sessions.connect_session(
            state.address,
            &waiting.guid,
            &waiting.token,
            self.onesync.is_some(),
        )
        else {
            self.reject(peer, "Invalid connection token received.");
            return;
        };

        if let Some(events) = &self.script_events {
            state
                .latent
                .set_pending_limit(StartupState::read(&events.state).latent_pending_limit());
        }
        let id = identity.net_id();
        let big = self.onesync.as_ref().is_some_and(OneSync::big);
        let slot = if self.onesync.is_some() {
            let Some(slot) = control::slot_id(slot_index, big) else {
                self.sessions.disconnect(state.address, id);
                self.reject(peer, "No OneSync player slot.");
                return;
            };
            Some(slot)
        } else {
            None
        };
        let player = state.player.insert(Player {
            id,
            identity,
            name,
            slot,
        });
        state.last_packet = Instant::now();
        let statistics = peer_statistics(self.host.peer(peer));
        self.sessions
            .update_player_peer_statistics([(id, state.address, statistics)]);
        let response = match slot {
            Some(slot) => {
                let local_slot = if big {
                    u16::from(control::HIGHEST_SLOT)
                } else {
                    slot
                };
                Packet::reliable(control::connect_ok(id, local_slot, control::clock_millis()))
            }
            None => connect_ok(id, self.host_player.as_ref()),
        };
        if self
            .host
            .peer_mut(peer)
            .send(GAME_CHANNEL, &response)
            .is_err()
        {
            self.disconnect(peer);
            return;
        }
        if let (Some(onesync), Some(slot)) = (&mut self.onesync, slot) {
            onesync.add_peer_at(id, slot);
            onesync.set_player_name(id, &player.name);
        }
        if self.trace_enabled {
            let host = self.host_player.as_ref().map(|host| host.net_id);
            eprintln!("FiveM peer admitted: player={id} host={host:?} onesync_slot={slot:?}");
        }
        self.send_frame(peer);
        if let Some(convars) = &self.convars {
            let values = StartupState::read(&convars.state).replicated_convars();
            let _ = self
                .host
                .peer_mut(peer)
                .send(GAME_CHANNEL, &convar_packet(&values));
        }
        if let (Some(join), Some(previous)) = (join, previous) {
            join.send(IncomingEvent::PlayerJoining {
                source: id,
                previous,
            });
        }
        if !self.announce_join(peer) {
            self.disconnect(peer);
            return;
        }
        self.send_object_ids(peer, id, if big { 4 } else { control::INITIAL_OBJECT_IDS });
    }

    fn reject(&mut self, peer: PeerID, reason: &str) {
        self.reject_with_reason(peer, reason, 3);
    }

    fn reject_with_reason(&mut self, peer: PeerID, reason: &str, code: u32) {
        self.send_error(peer, reason.as_bytes());
        self.host.peer_mut(peer).disconnect_now(0);
        self.remove(peer, reason, SERVER_DROP_RESOURCE, code);
    }

    fn send_error(&self, peer: PeerID, reason: &[u8]) {
        if let Some(state) = self.peers.get(&peer) {
            let mut error = OOB_PREFIX.to_vec();
            error.extend_from_slice(b"error ");
            error.extend_from_slice(reason);
            self.host.socket().send_datagram(
                EndpointPeer {
                    remote: state.address,
                    endpoint: state.endpoint,
                },
                &error,
            );
        }
    }

    fn update_player_administration(&mut self) {
        let updates = self.sessions.take_player_updates();
        if updates.is_empty() {
            return;
        }
        for update in updates {
            match update {
                PlayerUpdate::Renamed {
                    player,
                    old_name,
                    name,
                    resource,
                } => {
                    let Some(current) = self.peers.values_mut().find_map(|peer| {
                        peer.player
                            .as_mut()
                            .filter(|current| current.identity.same_session(&player))
                    }) else {
                        continue;
                    };
                    let args = rmp_serde::to_vec(&(current.id, old_name, &name, resource))
                        .expect("player fields serialize to MessagePack");
                    if let Some(sync) = &mut self.onesync {
                        sync.set_player_name(current.id, &name);
                    }
                    current.name = name;
                    self.broadcast(&client_event(b"onPlayerNameChanged\0", &args));
                }
                PlayerUpdate::Dropped {
                    player,
                    reason,
                    slot_index,
                } => {
                    let peer = self.peers.iter().find_map(|(&peer, state)| {
                        state
                            .player
                            .as_ref()
                            .is_some_and(|current| current.identity.same_session(&player))
                            .then_some(peer)
                    });
                    if let Some(peer) = peer {
                        self.send_error(peer, &reason);
                        self.disconnect(peer);
                    }
                    self.sessions.release_dropped_slot(slot_index);
                }
            }
        }
        self.host.flush();
    }

    async fn shutdown(&mut self, reason: &str) {
        let reason = format!("Server shutting down: {reason}");
        let peers: Vec<_> = self.peers.keys().copied().collect();
        for peer in peers {
            self.reject_with_reason(peer, &reason, 7);
        }
        self.host.flush();
        if let Some(events) = &self.script_events {
            while let Some(notice) = self.pending_drops.pop_front() {
                if events
                    .incoming
                    .send(IncomingEvent::PlayerDropped(notice))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }

    fn send_frame(&mut self, peer: PeerID) {
        let style = u8::from(self.onesync.as_ref().is_some_and(OneSync::arq));
        let frame = message("msgFrame", &[&[0; 5], &[style]]);
        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &frame);
        if let Some(state) = self.peers.get_mut(&peer) {
            state.last_frame = Instant::now();
        }
    }

    fn announce_join(&mut self, peer: PeerID) -> bool {
        let Some(joining) = self
            .peers
            .get(&peer)
            .and_then(|state| state.player.as_ref())
        else {
            return false;
        };
        if self.onesync.as_ref().is_some_and(OneSync::big) {
            let packet = slot_event(
                true,
                joining.id,
                &joining.name,
                u32::from(control::HIGHEST_SLOT),
            );
            return self.host.peer_mut(peer).send(GAME_CHANNEL, &packet).is_ok();
        }
        self.broadcast(&player_event(b"onPlayerJoining\0", joining));
        let recipient = self.host.peer_mut(peer);
        for player in self
            .peers
            .values()
            .filter_map(|state| state.player.as_ref())
        {
            let _ = recipient.send(GAME_CHANNEL, &player_event(b"onPlayerJoining\0", player));
        }
        true
    }

    fn elect_host(&mut self, peer: PeerID, body: &[u8]) {
        if self.host_player.is_some() {
            return;
        }
        let Ok(net_base) = body.try_into().map(u32::from_le_bytes) else {
            return;
        };
        let Some(player) = self
            .peers
            .get(&peer)
            .and_then(|state| state.player.as_ref())
        else {
            return;
        };
        self.host_player = Some(HostPlayer {
            peer,
            net_id: player.id,
            net_base,
        });
        self.sessions.set_legacy_host(player.id);
        if self.trace_enabled {
            eprintln!("FiveM legacy host elected: player={}", player.id);
        }
        self.broadcast(&host_change(player.id, net_base));
    }

    fn broadcast(&mut self, packet: &Packet) {
        for (&recipient, state) in &self.peers {
            if state.player.is_some() {
                let _ = self.host.peer_mut(recipient).send(GAME_CHANNEL, packet);
            }
        }
    }

    fn update_peers(&mut self, metrics: Option<&crate::metrics::Metrics>) {
        let started = Instant::now();
        if let Some(packet) = self.convars.as_mut().and_then(ReplicatedConvars::changes) {
            for (&peer, state) in &self.peers {
                if state.player.is_some() {
                    let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
                }
            }
        }
        let style_changed = self.onesync.as_mut().is_some_and(OneSync::refresh_settings);
        let mut expired = Vec::new();
        let mut frames = Vec::new();
        for (&peer, state) in &self.peers {
            let waiting_timed_out = state
                .waiting
                .as_ref()
                .is_some_and(|waiting| waiting.started.elapsed() >= HOST_WAIT_TIMEOUT);
            if waiting_timed_out || state.last_packet.elapsed() >= PEER_TIMEOUT {
                expired.push((peer, waiting_timed_out));
            } else if state.player.is_some()
                && (style_changed || state.last_frame.elapsed() >= FRAME_INTERVAL)
            {
                frames.push(peer);
            }
        }
        for (peer, waiting_timed_out) in expired {
            if waiting_timed_out {
                self.reject(peer, "Timed out waiting for the game host.");
            } else if let Some(state) = self.peers.get(&peer) {
                let elapsed = state.last_packet.elapsed().as_millis();
                self.reject_with_reason(
                    peer,
                    &format!("Server->client connection timed out. Last seen {elapsed} msec ago."),
                    5,
                );
            }
        }
        self.sessions
            .update_player_peer_statistics(self.peers.iter().filter_map(|(&peer, state)| {
                let player = state.player.as_ref()?;
                let statistics = peer_statistics(self.host.peer(peer));
                Some((player.id, state.address, statistics))
            }));
        for peer in frames {
            self.send_frame(peer);
        }
        if self.latent_events_enabled() {
            let now = Instant::now();
            let elapsed = now.duration_since(self.last_latent_tick);
            self.last_latent_tick = now;
            let mut budget = super::latent_events::MAX_SEND_PER_TICK;
            let mut peers: Vec<_> = self
                .peers
                .iter_mut()
                .filter(|(_, state)| state.player.is_some() && state.latent.has_transfers())
                .collect();
            let count = peers.len();
            if count > 0 {
                self.latent_cursor %= count;
                peers.rotate_left(self.latent_cursor);
                for (offset, (&peer, state)) in peers.into_iter().enumerate() {
                    let connection = self.host.peer_mut(peer);
                    state.latent.tick(now, elapsed, &mut budget, |packet| {
                        let _ = connection.send(DATA_CHANNEL, &packet);
                    });
                    if budget == 0 {
                        self.latent_cursor += offset + 1;
                        break;
                    }
                }
            }
        }
        if let Some(metrics) = metrics {
            metrics.observe_loop(crate::metrics::Loop::Network, started.elapsed());
        }
        let mut failed_announcements = Vec::new();
        if let Some(onesync) = &mut self.onesync {
            let _watch = crate::watchdog::sync();
            let started = Instant::now();
            let now = control::clock_millis();
            onesync.prune_arrays();
            onesync.process_world(now);
            for (id, grid) in onesync.population_updates(now) {
                if let Some((&peer, _)) = self
                    .peers
                    .iter()
                    .find(|(_, state)| state.player.as_ref().is_some_and(|player| player.id == id))
                {
                    let packet = message("msgWorldGrid3", &[&grid]);
                    if self
                        .host
                        .peer_mut(peer)
                        .send(DATA_CHANNEL, &packet)
                        .is_err()
                    {
                        onesync.resend_population_snapshot(id);
                    }
                }
            }
            for (&peer, state) in &mut self.peers {
                let Some(player) = &state.player else {
                    continue;
                };
                let connection = self.host.peer_mut(peer);
                let fragments = onesync.frame(player.id, now);
                if onesync.big()
                    && onesync
                        .take_slot_events(player.id)
                        .into_iter()
                        .any(|change| {
                            let packet = slot_event(
                                change.entered,
                                change.player,
                                &change.name,
                                u32::from(change.slot),
                            );
                            connection.send(GAME_CHANNEL, &packet).is_err()
                        })
                {
                    failed_announcements.push(peer);
                    continue;
                }
                if let Some(fragments) = fragments {
                    for data in fragments {
                        let _ = connection.send(DATA_CHANNEL, &Packet::always_unreliable(data));
                    }
                }
                onesync.send_array_updates(player.id, |payload| {
                    let packet = message(ARRAY_UPDATE_MESSAGE, &[payload]);
                    connection.send(GAME_CHANNEL, &packet).is_ok()
                });
                for update in onesync.state_bag_updates(player.id, &mut state.sent_bags) {
                    let packet = message(state_bag_ingress::LEGACY, &[&update.payload]);
                    if connection.send(DATA_CHANNEL, &packet).is_ok() {
                        update.mark_sent(&mut state.sent_bags);
                    }
                }
            }
            onesync.reap_state_bags(self.peers.values().map(|state| &state.sent_bags));
            if let Some(metrics) = metrics {
                metrics.observe_loop(crate::metrics::Loop::Sync, started.elapsed());
            }
        }
        for peer in failed_announcements {
            self.disconnect(peer);
        }
        self.resolve_pending_blips();
        for _ in 0..self.deferred_entity_rpcs.len() {
            if let Some(rpc) = self.deferred_entity_rpcs.pop_front() {
                self.send_entity_rpc(rpc);
            }
        }
    }

    fn disconnect(&mut self, peer: PeerID) {
        self.host.peer_mut(peer).disconnect_now(0);
        self.remove(peer, "Dropped.", SERVER_DROP_RESOURCE, 3);
    }

    fn remove(&mut self, peer: PeerID, reason: &str, resource: &'static str, code: u32) {
        let Some(state) = self.peers.remove(&peer) else {
            return;
        };
        if let Some(waiting) = state.waiting {
            self.waiting_order.retain(|queued| *queued != peer);
            self.sessions
                .cancel_pending(state.address, &waiting.guid, &waiting.token);
        }
        let Some(player) = state.player else {
            return;
        };
        if self.script_events.is_some()
            && let Some(snapshot) = self.sessions.begin_transport_drop(player.id, state.address)
        {
            self.pending_drops.push_back(PlayerDrop::new(
                self.sessions.clone(),
                snapshot,
                reason.to_owned(),
                resource,
                code,
            ));
        } else {
            self.sessions.disconnect(state.address, player.id);
        }
        if let Some(onesync) = &mut self.onesync {
            onesync.remove_peer(player.id);
        }
        if self.trace_enabled {
            eprintln!(
                "FiveM legacy peer disconnected: player={} routes_received={} routes_forwarded={} forwarded_bytes={}",
                player.id,
                state.routes.received,
                state.routes.forwarded,
                state.routes.forwarded_bytes
            );
        }

        if self
            .host_player
            .as_ref()
            .is_some_and(|host| host.peer == peer)
        {
            self.host_player = None;
            self.broadcast(&host_change(u16::MAX, u32::from(u16::MAX)));
        }
        if !self.onesync.as_ref().is_some_and(OneSync::big) {
            self.broadcast(&player_event(b"onPlayerDropped\0", &player));
        }
    }

    fn flush_player_drops(&mut self) {
        let Some(events) = &self.script_events else {
            self.pending_drops.clear();
            return;
        };
        while !self.pending_drops.is_empty() {
            match events.incoming.try_reserve() {
                Ok(permit) => {
                    let drop = self.pending_drops.pop_front().expect("pending drop");
                    permit.send(IncomingEvent::PlayerDropped(drop));
                }
                Err(mpsc::error::TrySendError::Full(())) => break,
                Err(mpsc::error::TrySendError::Closed(())) => {
                    self.pending_drops.clear();
                    break;
                }
            }
        }
    }
}

impl Drop for GameHost {
    fn drop(&mut self) {
        for (peer, state) in self.peers.drain() {
            if let Some(waiting) = state.waiting {
                self.sessions
                    .cancel_pending(state.address, &waiting.guid, &waiting.token);
            }
            if let Some(player) = state.player {
                self.sessions.disconnect(state.address, player.id);
            }
            self.host.peer_mut(peer).disconnect_now(0);
        }
    }
}

struct GameSocket {
    sockets: Arc<[UdpSocket]>,
    next_socket: usize,
    discovery: Discovery,
    sessions: Sessions,
    incoming: Vec<u8>,
    receive_budget: usize,
}

#[derive(Clone, Copy)]
struct EndpointPeer {
    remote: SocketAddr,
    endpoint: usize,
}

impl Address for EndpointPeer {
    fn same_host(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.remote.same_host(&other.remote)
    }

    fn same(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.remote == other.remote
    }

    fn is_broadcast(&self) -> bool {
        self.remote.is_broadcast()
    }
}

impl GameSocket {
    fn send_datagram(&self, address: EndpointPeer, packet: &[u8]) -> usize {
        self.sockets[address.endpoint]
            .try_send_to(packet, address.remote)
            .unwrap_or(0)
    }

    fn send_out_of_band(&self, remote: SocketAddr, packet: &[u8]) {
        for socket in self.sockets.iter() {
            let _ = socket.try_send_to(packet, remote);
        }
    }

    fn receive_datagram(&mut self) -> io::Result<Option<(usize, EndpointPeer)>> {
        for _ in 0..self.sockets.len() {
            let endpoint = self.next_socket;
            self.next_socket = (self.next_socket + 1) % self.sockets.len();
            match self.sockets[endpoint].try_recv_from(&mut self.incoming) {
                Ok((length, remote)) => {
                    return Ok(Some((length, EndpointPeer { remote, endpoint })));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::ConnectionReset
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }
}

impl Socket for GameSocket {
    type Address = EndpointPeer;
    type Error = io::Error;

    fn send(&mut self, address: EndpointPeer, buffer: &[u8]) -> io::Result<usize> {
        Ok(self.send_datagram(address, buffer))
    }

    fn receive(
        &mut self,
        buffer: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(EndpointPeer, PacketReceived)>> {
        while self.receive_budget != 0 {
            self.receive_budget -= 1;
            let Some((len, peer)) = self.receive_datagram()? else {
                return Ok(None);
            };
            let packet = &self.incoming[..len];
            if let Some(voice) = self.sessions.voice()
                && voice.datagram(&self.sockets, peer.endpoint, peer.remote, packet)
            {
                continue;
            }
            if packet.starts_with(OOB_PREFIX) {
                if let Some(response) = self.discovery.response(packet, peer.remote.ip()) {
                    self.send_out_of_band(peer.remote, &response);
                } else {
                    self.discovery
                        .handle_rcon(packet, peer.remote, &self.sockets);
                }
                continue;
            }
            let Some(header) = packet.get(..2).and_then(|header| header.try_into().ok()) else {
                continue;
            };
            let header = u16::from_be_bytes(header);
            if len > MTU_MAX
                || (header & ENET_HEADER_PEER_MASK == ENET_HEADER_PEER_MASK
                    && !initial_connect_hash(header, packet)
                        .is_some_and(|hash| self.sessions.allows_token_hash(hash, peer.remote)))
            {
                continue;
            }
            buffer[..len].copy_from_slice(packet);
            return Ok(Some((peer, PacketReceived::Complete(len))));
        }
        Ok(None)
    }
}

fn initial_connect_hash(header: u16, packet: &[u8]) -> Option<u32> {
    if header != ENET_INITIAL_HEADER {
        return None;
    }
    let (kind, body) = packet.get(4..)?.split_first()?;
    if *kind != ENET_CONNECT_COMMAND || body.len() + 1 != ENET_CONNECT_LENGTH {
        return None;
    }
    let token = body.last_chunk::<4>()?;
    Some(u32::from_be_bytes(*token))
}

fn read_message(packet: &[u8]) -> Option<(u32, &[u8])> {
    let (kind, body) = packet.split_at_checked(4)?;
    Some((u32::from_le_bytes(kind.try_into().ok()?), body))
}

fn read_command(body: &[u8]) -> Option<&str> {
    let length = usize::from(u16::from_le_bytes(*body.first_chunk::<2>()?));
    if !(1..=4096).contains(&length) || body.len() != length + 6 {
        return None;
    }
    let command = std::str::from_utf8(body.get(2..2 + length)?).ok()?;
    (!command.contains('\0')).then_some(command)
}

fn read_route(body: &[u8]) -> Option<(u16, &[u8])> {
    let (header, payload) = body.split_at_checked(4)?;
    if payload.is_empty() || payload.len() > usize::from(u16::MAX) {
        return None;
    }
    let destination = u16::from_le_bytes(*header.first_chunk::<2>()?);
    Some((destination, payload))
}

fn connect_fields(body: &[u8]) -> Option<(String, String)> {
    if body.len() > 1024 {
        return None;
    }
    let mut guid = None;
    let mut token = None;
    for (field, value) in form_urlencoded::parse(body) {
        match field.as_ref() {
            "guid" if guid.is_none() => guid = Some(value.into_owned()),
            "token" if token.is_none() => token = Some(value.into_owned()),
            "guid" | "token" => return None,
            _ => {}
        }
    }
    Some((guid?, token?))
}

fn token_hash(token: &str) -> u32 {
    rage_hash(token.bytes().map(|byte| byte.to_ascii_lowercase()))
}

fn packet_type(name: &str) -> u32 {
    rage_hash(name.bytes())
}

fn message(name: &str, body: &[&[u8]]) -> Packet {
    let mut data = packet_type(name).to_le_bytes().to_vec();
    for field in body {
        data.extend_from_slice(field);
    }
    Packet::reliable(data)
}

fn convar_packet<V: serde::Serialize>(values: &V) -> Packet {
    let payload = rmp_serde::to_vec(values).expect("console variables serialize to MessagePack");
    message("msgConVars", &[&payload])
}

fn connect_ok(id: u16, host: Option<&HostPlayer>) -> Packet {
    let (host_id, host_base) = host
        .map(|host| (i32::from(host.net_id), host.net_base as i32))
        .unwrap_or((-1, -1));
    let mut response = HANDSHAKE.to_le_bytes().to_vec();
    response.extend_from_slice(format!(" {id} {host_id} {host_base} -1 -1").as_bytes());
    Packet::reliable(response)
}

fn host_change(id: u16, base: u32) -> Packet {
    message("msgIHost", &[&id.to_le_bytes(), &base.to_le_bytes()])
}

fn player_event(event: &[u8], player: &Player) -> Packet {
    player_slot_event(
        event,
        player.id,
        &player.name,
        player.slot.map_or(u32::MAX, u32::from),
    )
}

fn slot_event(entered: bool, id: u16, name: &str, slot: u32) -> Packet {
    let event: &[u8] = if entered {
        b"onPlayerJoining\0"
    } else {
        b"onPlayerDropped\0"
    };
    player_slot_event(event, id, name, slot)
}

fn player_slot_event(event: &[u8], id: u16, name: &str, slot: u32) -> Packet {
    let args =
        rmp_serde::to_vec(&(id, name, slot)).expect("player fields serialize to MessagePack");
    client_event(event, &args)
}

fn client_event(event: &[u8], args: &[u8]) -> Packet {
    message(
        "msgNetEvent",
        &[
            &u16::MAX.to_le_bytes(),
            &(event.len() as u16).to_le_bytes(),
            event,
            args,
        ],
    )
}

#[cfg(test)]
mod tests {
    mod array_comparison;
    mod blips;
    mod control_override;
    mod entity_attachment;
    mod entity_creation;
    mod entity_physics;
    mod event_limits;
    mod ped_animation;
    mod ped_combat;
    mod ped_equipment;
    mod ped_movement;
    mod ped_probe;
    mod ped_relationship;
    mod ped_script_task;
    mod ped_state;
    mod player_sync;
    mod player_wanted;
    mod vehicle_access;
    mod vehicle_damage;

    use super::*;
    use std::net::{Ipv4Addr, UdpSocket as StdUdpSocket};

    mod aircraft_controls;
    mod aircraft_lock_on;
    mod entity_release;
    mod heli_health;
    mod remote_scene;
    mod rpc_inventory;
    mod vehicle_lights;

    #[test]
    fn route_statistics_distinguish_rejected_and_forwarded_packets() {
        let mut routes = RouteStats::default();
        assert_eq!(routes.record(None), None);
        assert_eq!(routes.record(Some((2, 15))), Some(2));
        assert_eq!(routes.record(Some((2, 3))), None);
        assert_eq!(routes.received, 3);
        assert_eq!(routes.forwarded, 2);
        assert_eq!(routes.forwarded_bytes, 18);
    }

    async fn next_packet(client: &mut Host<StdUdpSocket>) -> (u8, Packet) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(EventNoRef::Receive {
                    channel_id, packet, ..
                }) = client.service().unwrap().map(rusty_enet::Event::no_ref)
                {
                    return (channel_id, packet);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap()
    }

    async fn connect_client(
        server_address: SocketAddr,
        token: &str,
        guid: u64,
    ) -> (Host<StdUdpSocket>, PeerID) {
        let socket = StdUdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = Host::new(
            socket,
            HostSettings {
                channel_limit: 2,
                peer_limit: 1,
                ..HostSettings::default()
            },
        )
        .unwrap();
        let peer = client
            .connect(server_address, 2, token_hash(token))
            .unwrap()
            .id();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if matches!(
                    client.service().unwrap().map(rusty_enet::Event::no_ref),
                    Some(EventNoRef::Connect { .. })
                ) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        let mut data = HANDSHAKE.to_le_bytes().to_vec();
        data.extend_from_slice(format!("token={token}&guid={guid}").as_bytes());
        client
            .peer_mut(peer)
            .send(GAME_CHANNEL, &Packet::reliable(data))
            .unwrap();
        (client, peer)
    }

    async fn next_kind(client: &mut Host<StdUdpSocket>, kind: u32) -> (u8, Packet) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (channel, packet) = next_packet(client).await;
                if read_message(packet.data()).is_some_and(|(received, _)| received == kind) {
                    break (channel, packet);
                }
            }
        })
        .await
        .unwrap()
    }

    fn assert_player_event(packet: &Packet, event: &[u8], id: u16, name: &str) {
        assert_slot_event(packet, event, id, name, u32::MAX);
    }

    fn assert_slot_event(packet: &Packet, event: &[u8], id: u16, name: &str, slot: u32) {
        let (kind, body) = read_message(packet.data()).unwrap();
        assert_eq!(kind, packet_type("msgNetEvent"));
        assert_eq!(&body[..2], &u16::MAX.to_le_bytes());
        assert_eq!(&body[2..4], &(event.len() as u16).to_le_bytes());
        assert_eq!(&body[4..4 + event.len()], event);
        assert_eq!(
            rmp_serde::from_slice::<(u16, String, u32)>(&body[4 + event.len()..]).unwrap(),
            (id, name.into(), slot)
        );
    }

    fn claim_host(client: &mut Host<StdUdpSocket>, peer: PeerID, base: u32) {
        client
            .peer_mut(peer)
            .send(GAME_CHANNEL, &message("msgIHost", &[&base.to_le_bytes()]))
            .unwrap();
        client.flush();
    }

    async fn assert_host_change(client: &mut Host<StdUdpSocket>, id: u16, base: u32) {
        let (channel, packet) = next_kind(client, packet_type("msgIHost")).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(packet.data(), host_change(id, base).data());
    }

    async fn assert_waiting(client: &mut Host<StdUdpSocket>) {
        assert!(
            tokio::time::timeout(Duration::from_millis(100), next_packet(client))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn routes_onesync_arrays_to_late_peers_in_their_bucket() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::new(3);
        let tokens: Vec<_> = (1..=3)
            .map(|guid| {
                sessions
                    .admit(local.into(), guid, format!("Peer {guid}"))
                    .unwrap()
            })
            .collect();
        let world = crate::server::onesync::ScriptWorld::default();
        let mut onesync = OneSync::for_test(3);
        onesync.set_script_world(world.clone());
        let task = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(onesync))
                .run(server, Discovery::new("OneSync", "", "", "3".into(), 0)),
        );

        let (mut owner, owner_peer) = connect_client(server_address, &tokens[0], 1).await;
        next_kind(&mut owner, HANDSHAKE).await;
        let (mut other, _) = connect_client(server_address, &tokens[1], 2).await;
        next_kind(&mut other, HANDSHAKE).await;
        assert_eq!(world.set_player_bucket(2, 7), Some(0));

        let kind = packet_type(ARRAY_UPDATE_MESSAGE);
        owner
            .peer_mut(owner_peer)
            .send(
                GAME_CHANNEL,
                &message(ARRAY_UPDATE_MESSAGE, &[&[4, 49, 0, 3, 0], b"a\0b"]),
            )
            .unwrap();
        owner.flush();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), next_kind(&mut other, kind))
                .await
                .is_err()
        );
        let (mut late, late_peer) = connect_client(server_address, &tokens[2], 3).await;
        next_kind(&mut late, HANDSHAKE).await;
        let (channel, update) = next_kind(&mut late, kind).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(
            read_message(update.data()).unwrap().1,
            [4, 1, 0, 49, 0, 0, 0, 3, 0, 0, 0, b'a', 0, b'b']
        );

        assert_eq!(world.set_player_bucket(2, 0), Some(7));
        let (_, update) = next_kind(&mut other, kind).await;
        assert_eq!(read_message(update.data()).unwrap().1[11..], *b"a\0b");
        owner
            .peer_mut(owner_peer)
            .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
            .unwrap();
        owner.flush();
        tokio::time::timeout(Duration::from_secs(3), async {
            while world.player_bucket(1).is_some() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        late.peer_mut(late_peer)
            .send(
                GAME_CHANNEL,
                &message(ARRAY_UPDATE_MESSAGE, &[&[4, 49, 0, 1, 0, 42]]),
            )
            .unwrap();
        late.flush();
        let (_, replacement) = next_kind(&mut other, kind).await;
        assert_eq!(
            read_message(replacement.data()).unwrap().1,
            [4, 3, 0, 49, 0, 0, 0, 1, 0, 0, 0, 42]
        );
        task.abort();
    }

    #[tokio::test]
    async fn disconnects_only_the_peer_exceeding_the_resource_event_byte_burst() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::new(2);
        let token = sessions.admit(local.into(), 42, "First".into()).unwrap();
        let other_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
        let task = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(OneSync::for_test(2)))
                .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
        );
        let (mut client, peer) = connect_client(server_address, &token, 42).await;
        next_kind(&mut client, HANDSHAKE).await;
        let (mut other, _) = connect_client(server_address, &other_token, 43).await;
        next_kind(&mut other, HANDSHAKE).await;
        assert_eq!(sessions.connected_count(), 2);

        let name = b"probe:size\0";
        let payload = vec![0_u8; super::super::script_events::MAX_EVENT_PAYLOAD];
        client
            .peer_mut(peer)
            .send(
                GAME_CHANNEL,
                &message(
                    pistol::SERVER_EVENT,
                    &[&(name.len() as u16).to_le_bytes(), name, &payload],
                ),
            )
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while sessions.connected_count() == 2 {
                client.service().unwrap();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(sessions.connected_count(), 1);
        task.abort();
    }

    #[tokio::test]
    async fn arq_style_changes_reach_an_admitted_peer() -> Result<()> {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await?;
        let address = server.local_addr()?;
        let sessions = Sessions::new(1);
        let token = sessions.admit(local.into(), 42, "First".into()).unwrap();
        let sync = OneSync::for_test(1);
        let state = sync.test_state();
        let task = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(sync))
                .run(server, Discovery::new("OneSync", "", "", "1".into(), 0)),
        );
        let (mut client, _) = connect_client(address, &token, 42).await;
        for style in [0, 1, 0] {
            let (channel, frame) = next_kind(&mut client, packet_type("msgFrame")).await;
            assert_eq!(channel, GAME_CHANNEL);
            assert_eq!(
                read_message(frame.data()).unwrap().1,
                [0, 0, 0, 0, 0, style]
            );
            StartupState::write(&state).set_convar(
                b"onesync_automaticResend",
                if style == 0 { b"true" } else { b"false" },
            );
        }
        task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn admits_two_onesync_peers_without_electing_a_legacy_host() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::new(2);
        let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
        let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
        let task = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(OneSync::for_test(2)))
                .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
        );

        let (mut first, first_peer) = connect_client(server_address, &first, 42).await;
        let (mut second, _) = connect_client(server_address, &second, 43).await;
        for (client, id, slot, range_start) in [(&mut first, 1, 128, 0), (&mut second, 2, 127, 64)]
        {
            let (channel, connect_ok) = next_kind(client, HANDSHAKE).await;
            assert_eq!(channel, GAME_CHANNEL);
            let (_, fields) = read_message(connect_ok.data()).unwrap();
            let text = std::str::from_utf8(fields).unwrap();
            let timestamp = text.strip_prefix(&format!(" {id} -1 -1 {slot} ")).unwrap();
            assert!(timestamp.parse::<u64>().is_ok());

            let (channel, ids) = next_kind(client, packet_type("msgObjectIds")).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert_eq!(
                read_message(ids.data()).unwrap().1,
                [1, 0, range_start, 0, 63, 0]
            );
        }

        let request = [1, 2, 3, 4, 5, 6, 7, 8];
        first
            .peer_mut(first_peer)
            .send(DATA_CHANNEL, &message("msgTimeSyncReq", &[&request]))
            .unwrap();
        first.flush();
        let (channel, reply) = next_kind(&mut first, packet_type("msgTimeSync")).await;
        assert_eq!(channel, DATA_CHANNEL);
        let (_, reply) = read_message(reply.data()).unwrap();
        assert_eq!(reply.len(), 12);
        assert_eq!(reply[..8], request);
        assert_eq!(sessions.connected_count(), 2);
        task.abort();
    }

    fn send_transform_test_clones(
        client: &mut Host<StdUdpSocket>,
        peer: PeerID,
        fields: &[(usize, u64)],
    ) {
        let wire = super::super::onesync::encode_test_clone_bits(fields);
        let length = u16::try_from(wire.len()).unwrap().to_le_bytes();
        let packet = message("msgRoute", &[&u16::MAX.to_le_bytes(), &length, &wire]);
        client.peer_mut(peer).send(DATA_CHANNEL, &packet).unwrap();
        client.flush();
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust boat fixture"]
    async fn drives_boat_condition_comparison_peer() -> Result<()> {
        use anyhow::{Context, ensure};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server: SocketAddr = std::env::var("FX_BOAT_CONDITION_ADDRESS")?.parse()?;
        ensure!(server.ip().is_loopback(), "fixture is loopback-only");
        let guid = u64::from(getrandom::u32()?);
        let form = format!(
            "method=initConnect&name=Boat+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let request = format!(
            "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        );
        let mut connection = tokio::net::TcpStream::connect(server).await?;
        connection.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(10),
            connection.read_to_end(&mut response),
        )
        .await??;
        let body = response
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .context("missing HTTP response body")?;
        let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
        let token = session["token"].as_str().context("missing local token")?;
        let width = if session["onesync_lh"].as_bool().unwrap_or_default() {
            16
        } else {
            13
        };
        let (mut client, peer) = connect_client(server, token, guid).await;
        next_kind(&mut client, HANDSHAKE).await;
        client
            .peer_mut(peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        client.flush();
        let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
        let (_, ranges) = read_message(grant.data()).context("object ID grant")?;
        let object_id = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;

        let cases: [(&str, &[(usize, u64)]); 14] = [
            ("blank", &[]),
            ("set", &[(1, 1), (2, 2), (3, 0), (14, 0), (1, 0)]),
            ("clear", &[(1, 0), (2, 3), (3, 0), (14, 17), (1, 0)]),
            ("negative", &[(1, 0), (2, 2), (3, 0), (14, 0x200f), (2, 3)]),
            (
                "high-bit-with-resistance",
                &[(1, 1), (2, 0), (3, 0), (14, 0x2000), (2, 2), (16, 123)],
            ),
            ("high-bit", &[(1, 1), (2, 0), (3, 0), (14, 0x2000), (1, 0)]),
            (
                "zero-with-resistance",
                &[(1, 1), (2, 0), (3, 0), (14, 0), (2, 2), (16, 123)],
            ),
            (
                "both-zero",
                &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0)],
            ),
            (
                "timer-only",
                &[(1, 0), (2, 0), (3, 0), (14, 17), (2, 2), (16, 0)],
            ),
            (
                "resistance-high-bit",
                &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0x8000)],
            ),
            (
                "resistance-lsb",
                &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 1)],
            ),
            (
                "resistance-high-value",
                &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0x4000)],
            ),
            (
                "no-resistance-value",
                &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 3)],
            ),
            (
                "timer-and-resistance",
                &[(1, 0), (2, 0), (3, 0), (14, 13), (2, 2), (16, 123)],
            ),
        ];
        for (index, (phase, condition)) in cases.into_iter().enumerate() {
            let creating = index == 0;
            let mut clone = vec![(3, 5), (32, (index as u64 + 1) * 7)];
            clone.extend([
                (3, if creating { 1 } else { 2 }),
                (16, 14),
                (width, u64::from(object_id)),
            ]);
            if creating {
                clone.extend([(32, 0), (4, 2)]);
            }
            let mut tree = Vec::new();
            if creating {
                let model = rage_hash(b"dinghy".iter().copied());
                tree.extend([
                    (width, 110),
                    (32, u64::from(model)),
                    (4, 7),
                    (16, 5),
                    (1, 0),
                    (19, 1000),
                    (3, 2),
                    (32, 7),
                    (3, 0),
                    (1, 0),
                    (7, 0),
                ]);
            } else {
                let condition_length = condition.iter().map(|(width, _)| width).sum::<usize>();
                tree.extend([
                    (1, 0),
                    (3, 0b111),
                    (4, 0),
                    (1, 1),
                    (width, condition_length as u64),
                ]);
                tree.extend_from_slice(condition);
                tree.push((7, 0));
            }
            let tree_size = tree.iter().map(|(width, _)| width).sum::<usize>();
            let tree_bytes = tree_size.div_ceil(8);
            clone.push((12, tree_bytes as u64));
            clone.extend(tree);
            clone.push((tree_bytes * 8 - tree_size, 0));
            let wire = super::super::onesync::encode_test_clone_bits(&clone);
            let size = u16::try_from(wire.len())?.to_le_bytes();
            client.peer_mut(peer).send(
                DATA_CHANNEL,
                &message("msgRoute", &[&u16::MAX.to_le_bytes(), &size, &wire]),
            )?;
            client.flush();
            next_kind(&mut client, packet_type("msgPackedAcks")).await;

            let name = b"boat_condition:probe\0";
            let payload = rmp_serde::to_vec(&(phase, object_id))?;
            client.peer_mut(peer).send(
                GAME_CHANNEL,
                &message(
                    pistol::SERVER_EVENT,
                    &[&(name.len() as u16).to_le_bytes(), name, &payload],
                ),
            )?;
            client.flush();
            let recorded = tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let (_, packet) = next_kind(&mut client, packet_type("msgNetEvent")).await;
                    let (_, body) = read_message(packet.data()).unwrap();
                    let event = b"boat_condition:recorded\0";
                    if body.get(4..4 + event.len()) == Some(event) {
                        break rmp_serde::from_slice::<(String,)>(&body[4 + event.len()..]);
                    }
                }
            })
            .await??;
            ensure!(
                recorded.0 == phase,
                "unexpected boat probe phase {}",
                recorded.0
            );
        }
        Ok(())
    }

    fn train_clone_payload(width: usize, creating: bool, state: &[(usize, u64)]) -> Vec<u8> {
        let mut fields = Vec::new();
        if creating {
            let model = rage_hash(b"freight".iter().copied());
            fields.extend([
                (width, 110),
                (32, u64::from(model)),
                (4, 7),
                (16, 5),
                (1, 0),
                (19, 1000),
                (3, 2),
                (32, 7),
                (3, 0),
            ]);
        } else {
            fields.push((1, 0));
        }
        if state.is_empty() {
            fields.push((1, 0));
        } else {
            let length = state.iter().map(|(width, _)| width).sum::<usize>();
            fields.extend([(3, 0b111), (4, 0), (1, 1), (width, length as u64)]);
            fields.extend_from_slice(state);
            fields.push((6, 0));
        }
        fields.push((if creating { 7 } else { 1 }, 0));
        encode_train_bits(&fields)
    }

    fn encode_train_bits(fields: &[(usize, u64)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut offset = 0_usize;
        for &(width, value) in fields {
            assert!(width <= 64);
            for shift in (0..width).rev() {
                if offset.is_multiple_of(8) {
                    bytes.push(0);
                }
                bytes[offset / 8] |= (((value >> shift) & 1) as u8) << (7 - offset % 8);
                offset += 1;
            }
        }
        bytes
    }

    async fn send_train_clone(
        client: &mut Host<StdUdpSocket>,
        peer: PeerID,
        width: usize,
        object_id: u16,
        creating: bool,
        state: &[(usize, u64)],
    ) -> Result<()> {
        let tree = train_clone_payload(width, creating, state);
        let mut fields = vec![(3, 5), (32, if creating { 7 } else { 14 })];
        fields.extend([
            (3, if creating { 1 } else { 2 }),
            (16, 14),
            (width, u64::from(object_id)),
        ]);
        if creating {
            fields.extend([(32, 0), (4, 13)]);
        }
        fields.push((12, tree.len() as u64));
        fields.extend(tree.into_iter().map(|byte| (8, u64::from(byte))));
        let wire = super::super::onesync::encode_test_clone_bits(&fields);
        let size = u16::try_from(wire.len())?.to_le_bytes();
        client.peer_mut(peer).send(
            DATA_CHANNEL,
            &message("msgRoute", &[&u16::MAX.to_le_bytes(), &size, &wire]),
        )?;
        client.flush();
        next_kind(client, packet_type("msgPackedAcks")).await;
        Ok(())
    }

    async fn query_train_clone(
        client: &mut Host<StdUdpSocket>,
        peer: PeerID,
        phase: &str,
        object_id: u16,
    ) -> Result<()> {
        let name = b"train_state:probe\0";
        let payload = rmp_serde::to_vec(&(phase, object_id))?;
        client.peer_mut(peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &payload],
            ),
        )?;
        client.flush();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
                let (_, body) = read_message(packet.data()).unwrap();
                let event = b"train_state:recorded\0";
                if body.get(4..4 + event.len()) == Some(event) {
                    let (recorded,): (String,) = rmp_serde::from_slice(&body[4 + event.len()..])?;
                    anyhow::ensure!(recorded == phase, "unexpected train probe phase {recorded}");
                    return Ok(());
                }
            }
        })
        .await?
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust train state fixture"]
    async fn drives_train_state_comparison_peer() -> Result<()> {
        drive_train_comparison(false).await
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust train deletion fixture"]
    async fn drives_train_deletion_comparison_peer() -> Result<()> {
        drive_train_comparison(true).await
    }

    async fn drive_train_comparison(deletion: bool) -> Result<()> {
        use anyhow::{Context, ensure};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server: SocketAddr = std::env::var("FX_TRAIN_STATE_ADDRESS")?.parse()?;
        ensure!(server.ip().is_loopback(), "fixture is loopback-only");
        let guid = u64::from(getrandom::u32()?);
        let form = format!(
            "method=initConnect&name=Train+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let request = format!(
            "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        );
        let mut connection = tokio::net::TcpStream::connect(server).await?;
        connection.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(10),
            connection.read_to_end(&mut response),
        )
        .await??;
        let body = response
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .context("missing HTTP response body")?;
        let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
        let token = session["token"].as_str().context("missing local token")?;
        let width = if session["onesync_lh"].as_bool().unwrap_or_default() {
            16
        } else {
            13
        };
        let (mut client, peer) = connect_client(server, token, guid).await;
        next_kind(&mut client, HANDSHAKE).await;
        client
            .peer_mut(peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        client.flush();
        let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
        let (_, ranges) = read_message(grant.data()).context("object ID grant")?;
        let engine = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
        let caboose = engine + 1;
        let blank = engine + 2;
        let common = [
            (width, u64::from(engine)),
            (width, u64::from(caboose)),
            (width, u64::from(engine)),
            (32, 0),
            (8, 41),
        ];
        let train_state = |index, track, speed, state, flags| {
            let mut fields = common.to_vec();
            fields.extend([
                (8, index),
                (8, track),
                (8, 102),
                (8, speed),
                (3, state),
                (11, flags),
            ]);
            fields
        };

        send_train_clone(
            &mut client,
            peer,
            width,
            engine,
            true,
            &train_state(0, 3, 127, 3, 0b10001000100),
        )
        .await?;
        send_train_clone(
            &mut client,
            peer,
            width,
            caboose,
            true,
            &train_state(7, 3, 0xaf, 5, 0b00100000100),
        )
        .await?;
        send_train_clone(&mut client, peer, width, blank, true, &[]).await?;
        query_train_clone(&mut client, peer, "engine", engine).await?;
        query_train_clone(&mut client, peer, "caboose", caboose).await?;
        query_train_clone(&mut client, peer, "blank", blank).await?;
        send_train_clone(
            &mut client,
            peer,
            width,
            caboose,
            false,
            &train_state(8, 6, 0xc0, 2, 0b00001000000),
        )
        .await?;
        query_train_clone(&mut client, peer, "updated", caboose).await?;
        if deletion {
            query_train_clone(&mut client, peer, "delete_caboose", caboose).await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
            query_train_clone(&mut client, peer, "after_caboose", engine).await?;
            query_train_clone(&mut client, peer, "delete_blank", blank).await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
            query_train_clone(&mut client, peer, "after_blank", blank).await?;
        }
        Ok(())
    }

    async fn expect_rpc(
        client: &mut Host<StdUdpSocket>,
        hash: u64,
        resource: u32,
        context: u32,
        fields: &[&[u8]],
    ) {
        let (channel, packet) = next_kind(client, packet_type("msgRpcNative")).await;
        assert_eq!(channel, GAME_CHANNEL);
        let (_, body) = read_message(packet.data()).unwrap();
        let data = [
            &hash.to_le_bytes()[..],
            &resource.to_le_bytes(),
            &context.to_le_bytes(),
        ];
        let expected = data
            .into_iter()
            .chain(fields.iter().copied())
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(body, expected);
    }

    async fn expect_vehicle_setters(client: &mut Host<StdUdpSocket>, resource: u32, context: u32) {
        let body_health = 725.5_f32.to_le_bytes();
        let dirt = 8.5_f32.to_le_bytes();
        let colour_combinations = 7_i32.to_le_bytes();
        let primary = [18, 52, 86].map(i32::to_le_bytes);
        let secondary = [101, 67, 33].map(i32::to_le_bytes);
        let colours = [12, 34].map(i32::to_le_bytes);
        let door = 2_i32.to_le_bytes();
        let lock = 3_i32.to_le_bytes();
        let cases: [(u64, &[&[u8]]); 10] = [
            (0xcde5_e70c_1ddb_954c, &[&[1]]),
            (0xb77d_05ac_8c78_aadb, &[&body_health]),
            (0x33e8_cd33_22e2_fe31, &[&colour_combinations]),
            (0x4f1d_4be3_a7f2_4601, &[&colours[0], &colours[1]]),
            (
                0x7141_766f_91d1_5bea,
                &[&primary[0], &primary[1], &primary[2]],
            ),
            (
                0x36ce_d73b_fed8_9754,
                &[&secondary[0], &secondary[1], &secondary[2]],
            ),
            (0x79d3_b596_fe44_ee8b, &[&dirt]),
            (0xd4d4_f6a4_ab57_5a33, &[&door, &[0]]),
            (0xb664_292e_aecf_7fa6, &[&lock]),
            (0x95a8_8f0b_409c_da47, &[&[7, 0], b"FX38781"]),
        ];
        for (hash, fields) in cases {
            for _ in 0..2 {
                expect_rpc(client, hash, resource, context, fields).await;
            }
        }
        for text in [b"125".as_slice(), b"METAMETH", b"TABLE"] {
            let size = (text.len() as u16).to_le_bytes();
            expect_rpc(
                client,
                0x95a8_8f0b_409c_da47,
                resource,
                context,
                &[&size, text],
            )
            .await;
        }
    }

    async fn connect_rpc_comparison_peer(
        server: SocketAddr,
        guid: u64,
    ) -> Result<(Host<StdUdpSocket>, PeerID, bool)> {
        use anyhow::{Context, ensure};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        ensure!(server.ip().is_loopback(), "fixture is loopback-only");
        let form = format!(
            "method=initConnect&name=RPC+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let request = format!(
            "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        );
        let mut connection = tokio::net::TcpStream::connect(server).await?;
        connection.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(10),
            connection.read_to_end(&mut response),
        )
        .await??;
        let body = response
            .windows(4)
            .position(|field| field == b"\r\n\r\n")
            .context("invalid initConnect response")?;
        let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
        let token = session["token"]
            .as_str()
            .with_context(|| format!("missing local session token: {}", session["error"]))?;
        let (mut client, peer) = connect_client(server, token, guid).await;
        next_kind(&mut client, HANDSHAKE).await;
        let extended_ids = session["onesync_lh"].as_bool().unwrap_or_default();
        Ok((client, peer, extended_ids))
    }

    struct RpcComparisonPeer {
        host: Host<StdUdpSocket>,
        peer: PeerID,
        width: usize,
        first_object: u16,
    }

    impl RpcComparisonPeer {
        async fn connect(server: SocketAddr, guid: u64) -> Result<Self> {
            let (mut host, peer, extended) = connect_rpc_comparison_peer(server, guid).await?;
            host.peer_mut(peer)
                .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
            host.flush();
            let (_, grant) = next_kind(&mut host, packet_type("msgObjectIds")).await;
            let (_, ranges) = read_message(grant.data()).unwrap();
            Ok(Self {
                host,
                peer,
                width: if extended { 16 } else { 13 },
                first_object: u16::from_le_bytes(ranges[2..4].try_into()?) + 1,
            })
        }

        async fn create(&mut self, object: u16, net_type: u64, tree: &[(usize, u64)]) {
            let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
            let bytes = bits.div_ceil(8);
            let mut fields = vec![
                (3, 5),
                (32, 7),
                (3, 1),
                (16, 14),
                (self.width, object.into()),
                (32, 0),
                (4, net_type),
                (12, bytes as u64),
            ];
            fields.extend_from_slice(tree);
            fields.push((bytes * 8 - bits, 0));
            send_transform_test_clones(&mut self.host, self.peer, &fields);
            next_kind(&mut self.host, packet_type("msgPackedAcks")).await;
        }

        async fn create_automobile(&mut self, vehicle: u16) {
            let width = self.width;
            self.create(
                vehicle,
                0,
                &[
                    (width, 110),
                    (32, rage_hash("adder".bytes()).into()),
                    (4, 7),
                    (16, 0),
                    (1, 0),
                    (19, 1000),
                    (3, 0),
                    (32, 0),
                    (3, 0),
                    (width, 1),
                    (1, 1),
                    (8, 0),
                ],
            )
            .await
        }

        async fn create_player(&mut self) {
            self.create(
                self.first_object,
                11,
                &[(self.width, 5), (5, 0b11001), (14, 0)],
            )
            .await;
        }
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust vehicle RPC fixture"]
    async fn drives_vehicle_rpc_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_VEHICLE_RPC_ADDRESS")?.parse()?;
        let (mut first, first_peer, _) = connect_rpc_comparison_peer(server, 424_251).await?;
        let (mut second, _, _) = connect_rpc_comparison_peer(server, 424_252).await?;
        let name = b"vehicle_rpc:probe\0";
        first.peer_mut(first_peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &[0x90]],
            ),
        )?;
        first.flush();

        let (owner, observer, (channel, create)) = tokio::select! {
            packet = next_kind(&mut first, packet_type("msgRpcNative")) => (&mut first, &mut second, packet),
            packet = next_kind(&mut second, packet_type("msgRpcNative")) => (&mut second, &mut first, packet),
        };
        assert_eq!(channel, GAME_CHANNEL);
        let resource = rage_hash(b"native_vehicle_rpc".iter().copied());
        let (_, body) = read_message(create.data()).unwrap();
        assert_eq!(&body[..8], &0xaf35_d0d2_5830_51b0_u64.to_le_bytes());
        assert_eq!(&body[8..12], &resource.to_le_bytes());
        let token = u32::from_le_bytes(body[12..16].try_into().unwrap());
        expect_vehicle_setters(owner, resource, token | 0x8000_0000).await;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(observer, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );
        Ok(())
    }

    async fn expect_ped_setters(client: &mut Host<StdUdpSocket>, resource: u32, context: u32) {
        let component = [11, 18, 3, 1].map(i32::to_le_bytes).concat();
        let face = [3_i32.to_le_bytes(), (-0.5_f32).to_le_bytes()].concat();
        let blend = [21, 22, 23, 31, 32, 33].map(i32::to_le_bytes).concat();
        let mixes = [0.25, 0.5, 0.75].map(f32::to_le_bytes).concat();
        let overlay = [5, 7].map(i32::to_le_bytes).concat();
        let overlay_color = [5, 2, 13, 14].map(i32::to_le_bytes).concat();
        let prop = [1, 16, 5].map(i32::to_le_bytes).concat();
        let cases: [(u64, &[&[u8]]); 11] = [
            (0x0943_e5b8_e078_e76e, &[&2_i32.to_le_bytes()]),
            (0x262b_14f4_8d29_de80, &[&component]),
            (0x45ee_e615_8080_6d63, &[]),
            (0x50b5_6988_b170_afdf, &[&12_i32.to_le_bytes()]),
            (0x71a5_c1db_a060_049e, &[&face]),
            (0x9414_e18b_9434_c2fe, &[&blend, &mixes, &[1]]),
            (0x48f4_4967_fa05_cc1e, &[&overlay, &0.625_f32.to_le_bytes()]),
            (0x497b_f74a_7b9c_b952, &[&overlay_color]),
            (0x9337_6b65_a266_eb5f, &[&prop, &[1]]),
            (0xc8a9_481a_01e6_3c28, &[&1_i32.to_le_bytes()]),
            (0xc44a_a053_45c9_92c6, &[]),
        ];
        for (hash, fields) in cases {
            for _ in 0..2 {
                expect_rpc(client, hash, resource, context, fields).await;
            }
        }
        let blend = [41, 42, 43, 51, 52, 53].map(i32::to_le_bytes).concat();
        expect_rpc(
            client,
            0x9414_e18b_9434_c2fe,
            resource,
            context,
            &[&blend, &mixes, &[0]],
        )
        .await;
        expect_rpc(
            client,
            0x71a5_c1db_a060_049e,
            resource,
            context,
            &[&2_i32.to_le_bytes(), &0_f32.to_le_bytes()],
        )
        .await;
    }

    async fn expect_ped_inventory(client: &mut Host<StdUdpSocket>, resource: u32, context: u32) {
        let pistol = 0x1b06_d571_u32.to_le_bytes();
        let clip = 0xfed0_fd71_u32.to_le_bytes();
        let ammo = 42_i32.to_le_bytes();
        let negative_ammo = (-7_i32).to_le_bytes();
        let cases: [(u64, &[&[u8]]); 7] = [
            (0xd966_d51a_a5b2_8bb9, &[&pistol, &clip]),
            (0xbf0f_d6e5_6c96_4fcb, &[&pistol, &ammo, &[1, 0]]),
            (0xf25d_f915_fa38_c5f3, &[&[1]]),
            (0x1e8b_e90c_74fb_4c09, &[&pistol, &clip]),
            (0x4899_cb08_8edf_59b8, &[&pistol]),
            (0xadf6_92b2_5497_7c0c, &[&pistol, &[1]]),
            (0x14e5_6bc5_b5db_6a19, &[&pistol, &negative_ammo]),
        ];
        for (hash, fields) in cases {
            for _ in 0..2 {
                expect_rpc(client, hash, resource, context, fields).await;
            }
        }
        let no_ammo = 0_i32.to_le_bytes();
        expect_rpc(
            client,
            0xbf0f_d6e5_6c96_4fcb,
            resource,
            context,
            &[&pistol, &no_ammo, &[0, 2]],
        )
        .await;
        expect_rpc(
            client,
            0x14e5_6bc5_b5db_6a19,
            resource,
            context,
            &[&pistol, &no_ammo],
        )
        .await;
    }

    async fn expect_ped_task_resets(client: &mut Host<StdUdpSocket>, resource: u32, context: u32) {
        for hash in [
            0xe1ef_3c12_16af_f2cd,
            0xaaa3_4f8a_7cb3_2098,
            0x176c_ecf6_f920_d707,
            0xe1ef_3c12_16af_f2cd,
        ] {
            for _ in 0..2 {
                expect_rpc(client, hash, resource, context, &[]).await;
            }
        }
    }

    async fn expect_ped_protection(client: &mut Host<StdUdpSocket>, resource: u32, context: u32) {
        let cases: [(u64, &[&[u8]]); 10] = [
            (0xcea0_4d83_1352_64cc, &[&175_i32.to_le_bytes()]),
            (0xcea0_4d83_1352_64cc, &[&(-7_i32).to_le_bytes()]),
            (0xb128_3770_56a5_4e2a, &[&[1]]),
            (0xb128_3770_56a5_4e2a, &[&[2]]),
            (0x1913_fe4c_bf41_c463, &[&42_i32.to_le_bytes(), &[1]]),
            (0x1913_fe4c_bf41_c463, &[&43_i32.to_le_bytes(), &[0]]),
            (0xc1e8_a365_bf3b_29f2, &[&55_i32.to_le_bytes(), &[0]]),
            (0xc1e8_a365_bf3b_29f2, &[&56_i32.to_le_bytes(), &[255]]),
            (0x1913_fe4c_bf41_c463, &[&(-33_i32).to_le_bytes(), &[1]]),
            (0xcea0_4d83_1352_64cc, &[&0_i32.to_le_bytes()]),
        ];
        for (hash, fields) in cases {
            expect_rpc(client, hash, resource, context, fields).await;
        }
    }

    async fn drive_ped_probe(
        server: SocketAddr,
        name: &[u8],
    ) -> Result<(Host<StdUdpSocket>, Host<StdUdpSocket>, u32)> {
        let guid = u64::from(getrandom::u32()?) * 2;
        let (mut owner, owner_peer, extended_ids) =
            connect_rpc_comparison_peer(server, guid).await?;
        owner
            .peer_mut(owner_peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        owner.flush();
        let (_, grant) = next_kind(&mut owner, packet_type("msgObjectIds")).await;
        let (_, ranges) = read_message(grant.data()).unwrap();
        let object_id = u16::from_le_bytes(ranges[2..4].try_into().unwrap()) + 1;
        let (mut observer, observer_peer, _) =
            connect_rpc_comparison_peer(server, guid + 1).await?;
        let id_width: usize = if extended_ids { 16 } else { 13 };
        let tree_bytes = (id_width + 19).div_ceil(8);
        send_transform_test_clones(
            &mut owner,
            owner_peer,
            &[
                (3, 1),
                (16, 14),
                (id_width, u64::from(object_id)),
                (32, 0),
                (4, 11),
                (12, tree_bytes as u64),
                (id_width, 5),
                (5, 0b11001),
                (tree_bytes * 8 - id_width - 5, 0),
            ],
        );
        next_kind(&mut owner, packet_type("msgPackedAcks")).await;

        let payload = rmp_serde::to_vec(&(object_id,))?;
        observer.peer_mut(observer_peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &payload],
            ),
        )?;
        observer.flush();
        Ok((owner, observer, u32::from(object_id)))
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust ped appearance fixture"]
    async fn drives_ped_appearance_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_PED_RPC_ADDRESS")?.parse()?;
        let (mut owner, observer, context) =
            drive_ped_probe(server, b"ped_appearance:probe\0").await?;
        let resource = rage_hash(b"native_ped_appearance".iter().copied());
        expect_ped_setters(&mut owner, resource, context).await;
        expect_no_observer_rpc(observer).await;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust ped inventory fixture"]
    async fn drives_ped_inventory_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_PED_INVENTORY_ADDRESS")?.parse()?;
        let (mut owner, observer, context) = drive_ped_probe(server, b"ped_weapon:probe\0").await?;
        let resource = rage_hash(b"native_ped_weapon".iter().copied());
        expect_ped_inventory(&mut owner, resource, context).await;
        expect_no_observer_rpc(observer).await;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust ped task reset fixture"]
    async fn drives_ped_task_reset_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_PED_TASK_RESET_ADDRESS")?.parse()?;
        let (mut owner, observer, context) =
            drive_ped_probe(server, b"ped_task_reset:probe\0").await?;
        let resource = rage_hash(b"native_ped_task_reset".iter().copied());
        expect_ped_task_resets(&mut owner, resource, context).await;
        expect_no_observer_rpc(observer).await;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust ped protection fixture"]
    async fn drives_ped_protection_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_PED_PROTECTION_ADDRESS")?.parse()?;
        let (mut owner, observer, context) =
            drive_ped_probe(server, b"ped_protection:probe\0").await?;
        let resource = rage_hash(b"native_ped_protection".iter().copied());
        expect_ped_protection(&mut owner, resource, context).await;
        expect_no_observer_rpc(observer).await;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires an isolated loopback stock or Rust player control RPC fixture"]
    async fn drives_player_control_comparison_peers() -> Result<()> {
        let server = std::env::var("FX_PLAYER_CONTROL_ADDRESS")?.parse()?;
        let guid = u64::from(getrandom::u32()?) * 2;
        let (mut owner, _, _) = connect_rpc_comparison_peer(server, guid).await?;
        let (mut observer, peer, _) = connect_rpc_comparison_peer(server, guid + 1).await?;
        let name = b"player_control:probe\0";
        let args = rmp_serde::to_vec(&(0_u8,))?;
        observer.peer_mut(peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &args],
            ),
        )?;
        observer.flush();
        let target = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (_, receipt) = next_kind(&mut observer, packet_type("msgNetEvent")).await;
                let (_, body) = read_message(receipt.data()).unwrap();
                let (name, args) = split_client_event(&body[2..]).unwrap();
                if name == b"player_control:target" {
                    let (target,): (u16,) = rmp_serde::from_slice(args)?;
                    break Ok::<_, anyhow::Error>(target);
                }
            }
        })
        .await??;
        let stock = include_str!("../../tests/fixtures/onesync-player-control/stock-wire.log");
        for expected in stock.lines() {
            use std::fmt::Write as _;

            let (channel, packet) = next_kind(&mut owner, packet_type("msgRpcNative")).await;
            assert_eq!(channel, GAME_CHANNEL);
            let (_, body) = read_message(packet.data()).unwrap();
            assert_eq!(body[12..14], target.to_le_bytes());
            let mut observed = String::new();
            for byte in body[..12].iter().chain(&body[14..]) {
                write!(observed, "{byte:02x}")?;
            }
            assert_eq!(observed, expected);
        }
        expect_no_observer_rpc(owner).await;
        expect_no_observer_rpc(observer).await;
        Ok(())
    }

    async fn expect_no_observer_rpc(mut observer: Host<StdUdpSocket>) {
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut observer, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn routes_lua_transform_alias_and_vehicle_rpcs_over_enet() -> Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
            server::ScriptWorld,
        };
        use std::fs;

        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await?;
        let address = server.local_addr()?;
        let sessions = Sessions::new(3);
        let token_one = sessions
            .admit(local.into(), 42, "First".into())
            .map_err(anyhow::Error::msg)?;
        let token_two = sessions
            .admit(local.into(), 43, "Second".into())
            .map_err(anyhow::Error::msg)?;
        let (incoming, _client_events) = mpsc::channel(16);
        let (server_events, outgoing) = mpsc::channel(128);
        let world = ScriptWorld::default();
        let mut onesync = OneSync::for_test(3);
        onesync.set_script_world(world.clone());
        let task = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(onesync))
                .with_script_events(Some(GameEvents {
                    incoming,
                    outgoing,
                    state: StartupState::new(&ServerConfig::default()),
                }))
                .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
        );

        let (mut owner, owner_peer) = connect_client(address, &token_one, 42).await;
        let (mut observer, observer_peer) = connect_client(address, &token_two, 43).await;
        for peer in [&mut owner, &mut observer] {
            next_kind(peer, HANDSHAKE).await;
            next_kind(peer, packet_type("msgObjectIds")).await;
        }

        for (client, peer, object) in [
            (&mut owner, owner_peer, 1),
            (&mut observer, observer_peer, 65),
        ] {
            send_transform_test_clones(
                client,
                peer,
                &[
                    (3, 1),
                    (16, 14),
                    (13, object),
                    (32, 0),
                    (4, 11),
                    (12, 4),
                    (13, 5),
                    (5, 0b11001),
                    (14, 0),
                ],
            );
            next_kind(client, packet_type("msgPackedAcks")).await;
            let entity = world.entity_for_object(object as u16).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
        }
        send_transform_test_clones(
            &mut owner,
            owner_peer,
            &[
                (3, 1),
                (16, 14),
                (13, 2),
                (32, 0),
                (4, 0),
                (12, 8),
                (13, 5),
                (5, 0b11001),
                (13, 5),
                (5, 0b11001),
                (28, 0),
            ],
        );
        next_kind(&mut owner, packet_type("msgPackedAcks")).await;
        let vehicle = world.entity_for_object(2).unwrap();
        assert!(world.resolve_creation(vehicle.handle, true));

        let directory = tempfile::tempdir()?;
        let probe = directory.path().join("transform_rpc");
        fs::create_dir(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        let script = probe.join("probe.lua");
        fs::write(
            &script,
            [
                include_str!("../../tests/fixtures/onesync-vehicle-rpc/native_vehicle_rpc/server.lua"),
                include_str!("../../tests/fixtures/onesync-ped-appearance/native_ped_appearance/server.lua"),
                include_str!("../../tests/fixtures/onesync-ped-weapon/native_ped_weapon/server.lua"),
                include_str!("../../tests/fixtures/onesync-ped-task-reset/native_ped_task_reset/server.lua"),
                include_str!("../../tests/fixtures/onesync-ped-protection/native_ped_protection/server.lua"),
                r#"
local player = 1
local vehicle = NetworkGetEntityFromNetworkId(2)
assert(vehicle ~= 0)
assert(Citizen.InvokeNative(0xdf70b41b, player, vector3(100.25, -5.5, 2.75), true, false, 1, nil) == false)
assert(SetEntityRotation(vehicle, 1.0, -2.0, 3.0, 2, true) == false)
assert(Citizen.InvokeNative(0xff5a1988, vehicle, 4.0, -5.5, 6.25) == false)
assert(FreezeEntityPosition(vehicle, true) == false)
assert(SetEntityHeading(vehicle, 32) == false)
assert(SetEntityHeading(-1, 180.0) == false)
assert(SetEntityHeading(0x2ffff, 180.0) == false)
run_cases("live", vehicle)
run_ped_cases("live", NetworkGetEntityFromNetworkId(1))
run_ped_inventory("live", NetworkGetEntityFromNetworkId(1))
run_ped_task_resets("live", NetworkGetEntityFromNetworkId(1))
run_ped_protection("live", NetworkGetEntityFromNetworkId(1))
local pending = CreateVehicle('blista', 0.0, 0.0, 0.0, 0.0, true, true)
assert(pending ~= 0)
assert(SetEntityHeading(pending, 125.5) == false)
"#,
            ]
            .concat(),
        )?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("transform_rpc".to_owned());
        let start = || {
            ScriptRuntime::start_with_state(
                &catalog,
                &config,
                StartupState::new(&config),
                Some(sessions.clone()),
                Some(server_events.clone()),
                Some(world.clone()),
            )
        };
        let _scripts = start()?;

        let resource = rage_hash(b"transform_rpc".iter().copied());
        expect_rpc(
            &mut owner,
            0x0684_3da7_060a_026b,
            resource,
            1,
            &[
                &100.25_f32.to_le_bytes(),
                &(-5.5_f32).to_le_bytes(),
                &2.75_f32.to_le_bytes(),
                &[1, 0, 1, 0],
            ],
        )
        .await;
        expect_rpc(
            &mut owner,
            0x8524_a8b0_171d_5e07,
            resource,
            2,
            &[
                &1.0_f32.to_le_bytes(),
                &(-2.0_f32).to_le_bytes(),
                &3.0_f32.to_le_bytes(),
                &2_i32.to_le_bytes(),
                &[1],
            ],
        )
        .await;
        expect_rpc(
            &mut owner,
            0x1c99_bb7b_6e96_d16f,
            resource,
            2,
            &[
                &4.0_f32.to_le_bytes(),
                &(-5.5_f32).to_le_bytes(),
                &6.25_f32.to_le_bytes(),
            ],
        )
        .await;
        expect_rpc(&mut owner, 0x428c_a6db_d109_4446, resource, 2, &[&[1]]).await;
        expect_rpc(
            &mut owner,
            0x8e25_30aa_8ada_980e,
            resource,
            2,
            &[&32_u32.to_le_bytes()],
        )
        .await;
        expect_vehicle_setters(&mut owner, resource, 2).await;
        expect_ped_setters(&mut owner, resource, 1).await;
        expect_ped_inventory(&mut owner, resource, 1).await;
        expect_ped_task_resets(&mut owner, resource, 1).await;
        expect_ped_protection(&mut owner, resource, 1).await;
        let (channel, create) = next_kind(&mut owner, packet_type("msgRpcNative")).await;
        assert_eq!(channel, GAME_CHANNEL);
        let (_, body) = read_message(create.data()).unwrap();
        assert_eq!(&body[..8], &0xaf35_d0d2_5830_51b0_u64.to_le_bytes());
        let token = u32::from_le_bytes(body[12..16].try_into().unwrap());
        expect_rpc(
            &mut owner,
            0x8e25_30aa_8ada_980e,
            resource,
            token | 0x8000_0000,
            &[&125.5_f32.to_le_bytes()],
        )
        .await;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut observer, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );

        tokio::time::timeout(Duration::from_secs(3), async {
            while world.entity_for_object(2).unwrap().owner != 2 {
                send_transform_test_clones(&mut owner, owner_peer, &[(3, 4), (16, 2), (13, 2)]);
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await?;
        fs::write(
            &script,
            r#"
local vehicle = NetworkGetEntityFromNetworkId(2)
local wrapper = setmetatable({}, {__data = function() return vehicle end})
assert(SetEntityHeading(wrapper, {__data = 135.5}) == false)
assert(SetVehicleAlarm(wrapper, {__data = true}) == false)
"#,
        )?;
        let _scripts = start()?;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut observer, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );
        send_transform_test_clones(
            &mut observer,
            observer_peer,
            &[(3, 2), (16, 14), (13, 2), (12, 0)],
        );
        expect_rpc(
            &mut observer,
            0x8e25_30aa_8ada_980e,
            resource,
            2,
            &[&135.5_f32.to_le_bytes()],
        )
        .await;
        expect_rpc(&mut observer, 0xcde5_e70c_1ddb_954c, resource, 2, &[&[1]]).await;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut owner, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );
        fs::write(
            &script,
            r#"
assert(rawequal(ApplyPedOverlay, AddPedDecorationFromHashes))
assert(rawequal(SetPedDecoration, AddPedDecorationFromHashes))
assert(rawequal(SetPedHairColor, SetPedHairTint))
assert(rawequal(N_0xce5d0e5e315db238, AddBlipForArea))
assert(select('#', ApplyPedOverlay(1, 'collection', 55)) == 1)
assert(SetPedDecoration(1, 0x87654321, -1) == false)
assert(SetPedHairColor(1, 5, 6) == false)
local area = AddBlipForArea(10.0, -20.0, 30.0, 40.0, 50.0)
local alias = N_0xce5d0e5e315db238(vector3(11.0, -21.0, 31.0), 41.0, 51.0)
assert(math.type(area) == 'integer' and math.type(alias) == 'integer')
assert(area == 0x1000001 and alias == 0x1000002)
assert(SetPedHairColor(1, 7, 8) == false)
"#,
        )?;
        let _scripts = start()?;
        expect_rpc(
            &mut owner,
            0x5f5d_1665_e352_a839,
            resource,
            1,
            &[
                &rage_hash(b"collection".iter().copied()).to_le_bytes(),
                &55_i32.to_le_bytes(),
            ],
        )
        .await;
        expect_rpc(
            &mut owner,
            0x5f5d_1665_e352_a839,
            resource,
            1,
            &[&0x8765_4321_u32.to_le_bytes(), &(-1_i32).to_le_bytes()],
        )
        .await;
        expect_rpc(
            &mut owner,
            0x4cff_c654_54c9_3a49,
            resource,
            1,
            &[&5_i32.to_le_bytes(), &6_i32.to_le_bytes()],
        )
        .await;

        async fn expect_blips(client: &mut Host<StdUdpSocket>, resource: u32) {
            for (token, dimensions) in [
                (1, [10.0_f32, -20.0, 30.0, 40.0, 50.0]),
                (2, [11.0, -21.0, 31.0, 41.0, 51.0]),
            ] {
                let wire = dimensions.map(f32::to_le_bytes);
                let fields = wire.each_ref().map(|value| &value[..]);
                expect_rpc(client, 0xce5d_0e5e_315d_b238, resource, token, &fields).await;
            }
        }
        expect_blips(&mut owner, resource).await;
        expect_blips(&mut observer, resource).await;

        let late_token = sessions
            .admit(local.into(), 44, "Late".into())
            .map_err(anyhow::Error::msg)?;
        let (mut late, late_peer) = connect_client(address, &late_token, 44).await;
        next_kind(&mut late, HANDSHAKE).await;
        next_kind(&mut late, packet_type("msgObjectIds")).await;
        send_transform_test_clones(
            &mut late,
            late_peer,
            &[
                (3, 1),
                (16, 14),
                (13, 129),
                (32, 0),
                (4, 11),
                (12, 4),
                (13, 5),
                (5, 0b11001),
                (14, 0),
            ],
        );

        expect_blips(&mut late, resource).await;
        let ready = b"rust_blips:ready\0";
        late.peer_mut(late_peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(ready.len() as u16).to_le_bytes(), ready, &[0x90]],
            ),
        )?;
        late.flush();
        for token in [1, 2] {
            let args = loop {
                let (channel, packet) = next_kind(&mut late, packet_type("msgNetEvent")).await;
                let (_, body) = read_message(packet.data()).unwrap();
                let (name, args) = split_client_event(&body[2..]).unwrap();
                if name == b"rust_blips:apply" {
                    assert_eq!(channel, GAME_CHANNEL);
                    break args.to_vec();
                }
            };
            let (id, kind, values): (u32, String, Vec<f32>) = rmp_serde::from_slice(&args)?;
            assert_eq!(id, token);
            assert_eq!(kind, "area");
            assert_eq!(values.len(), 5);
            assert_eq!(values[0], 9.0 + token as f32);
        }
        expect_rpc(
            &mut owner,
            0x4cff_c654_54c9_3a49,
            resource,
            1,
            &[&7_i32.to_le_bytes(), &8_i32.to_le_bytes()],
        )
        .await;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut late, packet_type("msgRpcNative"))
            )
            .await
            .is_err()
        );
        task.abort();
        Ok(())
    }

    #[tokio::test]
    #[ignore = "opens 1000 simultaneous loopback ENet connections"]
    async fn big_mode_thousand_enet_connections() -> Result<()> {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await?;
        let address = server.local_addr()?;
        let capacity = 1000_u16;
        let sessions = Sessions::new(capacity);
        let mut sync = OneSync::for_test_with_id_width(capacity, true);
        sync.enable_big_for_test();
        let task = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(sync))
                .run(
                    server,
                    Discovery::new("OneSync", "", "", capacity.to_string(), 0),
                ),
        );
        let mut clients = tokio::task::JoinSet::new();
        let (ready, mut grants) = mpsc::channel(20);
        let mut objects = std::collections::BTreeSet::new();
        for batch in 0..50_u64 {
            for guid in (batch * 20 + 1)..=(batch + 1) * 20 {
                let name = format!("Client {guid}");
                let token = sessions
                    .admit(local.into(), guid, name.clone())
                    .map_err(anyhow::Error::msg)?;
                let ready = ready.clone();
                clients.spawn(async move {
                    let (mut client, _) = connect_client(address, &token, guid).await;
                    let (_, response) = next_kind(&mut client, HANDSHAKE).await;
                    let fields = std::str::from_utf8(read_message(response.data()).unwrap().1)
                        .unwrap()
                        .split_whitespace()
                        .collect::<Vec<_>>();
                    assert_eq!(&fields[1..4], ["-1", "-1", "128"]);
                    let id = fields[0].parse().unwrap();
                    let (_, event) = next_kind(&mut client, packet_type("msgNetEvent")).await;
                    assert_slot_event(&event, b"onPlayerJoining\0", id, &name, 128);
                    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
                    let bytes = read_message(grant.data()).unwrap().1;
                    assert_eq!(&bytes[..2], &[1, 0]);
                    assert_eq!(&bytes[4..], &[3, 0]);
                    let first = u16::from_le_bytes([bytes[2], bytes[3]]) + 1;
                    ready.send(first).await.unwrap();
                    loop {
                        assert!(!matches!(
                            client.service().unwrap(),
                            Some(rusty_enet::Event::Disconnect { .. })
                        ));
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                });
            }
            for _ in 0..20 {
                tokio::select! {
                    first = tokio::time::timeout(Duration::from_secs(10), grants.recv()) => {
                        let first = first?.context("missing initial grant")?;
                        for object in first..first + 4 {
                            assert!(objects.insert(object));
                        }
                    }
                    result = clients.join_next() => anyhow::bail!("unexpected peer exit: {result:?}"),
                }
            }
        }
        assert_eq!(sessions.connected_count(), 1000);
        assert_eq!(objects.len(), 4000);
        assert!(sessions.admit(local.into(), 1001, "Extra".into()).is_err());
        task.abort();
        clients.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn admits_all_local_onesync_slots_and_grants_distinct_objects() {
        let capacity = crate::config::MAX_LOCAL_ONESYNC_CLIENTS;
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let address = server.local_addr().unwrap();
        let sessions = Sessions::new(capacity);
        let task = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(OneSync::for_test(capacity)))
                .run(
                    server,
                    Discovery::new("OneSync", "", "", capacity.to_string(), 0),
                ),
        );
        let mut clients = Vec::new();
        for id in 1..=capacity {
            let guid = u64::from(id);
            let token = sessions
                .admit(local.into(), guid, format!("Client {id}"))
                .unwrap();
            let (mut client, _) = connect_client(address, &token, guid).await;
            let (_, response) = next_kind(&mut client, HANDSHAKE).await;
            let (_, fields) = read_message(response.data()).unwrap();
            let slot = 129 - id;
            assert!(
                std::str::from_utf8(fields)
                    .unwrap()
                    .starts_with(&format!(" {id} -1 -1 {slot} "))
            );
            let (_, ids) = next_kind(&mut client, packet_type("msgObjectIds")).await;
            let [low, high] = ((id - 1) * 64).to_le_bytes();
            assert_eq!(
                read_message(ids.data()).unwrap().1,
                [1, 0, low, high, 63, 0]
            );
            let (channel, clones) = next_kind(&mut client, packet_type("msgPackedClones")).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert!(read_message(clones.data()).unwrap().1.len() > 8);
            clients.push(client);
        }
        assert_eq!(sessions.connected_count(), capacity as usize);
        assert!(
            sessions
                .admit(local.into(), u64::from(capacity) + 1, "Extra".into())
                .is_err()
        );
        task.abort();
    }

    #[tokio::test]
    async fn sends_population_grid_deltas_and_keeps_a_disabled_bucket_on_the_wire() -> Result<()> {
        const PLAYER_AT_ORIGIN: &[u8] = b"\x20\x01\xc0\x01\x00\x00\x00\x07\xb0\x0d\x00\x2e\x40\x40\x29\x00\x40\x10\x0c\x80\x00\x00\x00\xe0";

        let local = Ipv4Addr::LOCALHOST;
        let socket = UdpSocket::bind((local, 0)).await?;
        let address = socket.local_addr()?;
        let sessions = Sessions::new(1);
        let token = sessions
            .admit(local.into(), 42, "First".into())
            .map_err(anyhow::Error::msg)?;
        let world = crate::server::ScriptWorld::default();
        let mut onesync = OneSync::for_test(1);
        onesync.set_script_world(world.clone());
        onesync.enable_population_for_test();
        let task = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(onesync))
                .run(socket, Discovery::new("OneSync", "", "", "1".to_owned(), 0)),
        );
        let (mut client, peer) = connect_client(address, &token, 42).await;
        next_kind(&mut client, HANDSHAKE).await;
        next_kind(&mut client, packet_type("msgObjectIds")).await;

        let bytes = lz4_flex::block::compress(PLAYER_AT_ORIGIN);
        let route = message(
            "msgRoute",
            &[
                &u16::MAX.to_le_bytes(),
                &((bytes.len() + 4) as u16).to_le_bytes(),
                &packet_type("netclones").to_le_bytes(),
                &bytes,
            ],
        );
        client.peer_mut(peer).send(DATA_CHANNEL, &route)?;
        client.flush();
        let (channel, snapshot) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
        assert_eq!(channel, DATA_CHANNEL);
        let (_, initial) = read_message(snapshot.data()).unwrap();
        assert_eq!(&initial[..8], &[0, 0, 0, 0, 128, 0, 0, 0]);
        assert_eq!(initial[8..], [0, 0, 255, 255].repeat(32));

        for index in 0..25_u8 {
            let (channel, update) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert_eq!(
                read_message(update.data()).unwrap().1,
                &[
                    index * 4,
                    0,
                    0,
                    0,
                    4,
                    0,
                    0,
                    0,
                    52 + index / 5,
                    52 + index % 5,
                    1,
                    0
                ],
            );
        }
        world.set_population(0, false);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(150),
                next_kind(&mut client, packet_type("msgWorldGrid3")),
            )
            .await
            .is_err()
        );
        world.set_player_bucket(1, 7);
        let (channel, cleared) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(cleared.data(), snapshot.data());
        task.abort();
        Ok(())
    }

    fn read_bits(bytes: &[u8], offset: usize, width: usize) -> u64 {
        (offset..offset + width).fold(0, |value, index| {
            (value << 1) | u64::from((bytes[index / 8] >> (7 - index % 8)) & 1)
        })
    }

    #[tokio::test]
    async fn uses_the_advertised_clone_width_in_admitted_onesync_sessions() -> Result<()> {
        use crate::config::OneSyncSettings;
        use std::{
            io::{Read, Write},
            net::TcpStream,
        };
        use tokio::net::TcpListener;

        fn fields(iter: impl IntoIterator<Item = (usize, u64)>) -> Vec<u8> {
            let mut bits = Vec::new();
            let mut offset = 0_usize;
            for (width, field) in iter {
                for shift in (0..width).rev() {
                    if offset.is_multiple_of(8) {
                        bits.push(0);
                    }
                    bits[offset / 8] |= (((field >> shift) & 1) as u8) << (7 - offset % 8);
                    offset += 1;
                }
            }
            bits
        }

        async fn admit(address: SocketAddr, guid: u64) -> Result<serde_json::Value> {
            tokio::task::spawn_blocking(move || {
                let mut stream = TcpStream::connect(address)?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let body = format!("method=initConnect&name=Probe{guid}&guid={guid}&protocol=12&gameName=gta5");
                write!(stream, "POST /client HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len())?;
                let mut response = String::new();
                stream.read_to_string(&mut response)?;
                let (_, body) = response.split_once("\r\n\r\n").context("missing HTTP response body")?;
                Ok(serde_json::from_str(body)?)
            }).await?
        }

        fn send_player(
            client: &mut Host<StdUdpSocket>,
            peer: PeerID,
            object: u16,
            width: usize,
        ) -> Result<()> {
            let tree = fields([
                (width, 5),
                (5, 25),
                (7, 0),
                (1, 1),
                (width, 26),
                (10, 512),
                (10, 512),
                (6, 24),
                (1, 1),
                (width, 37),
                (37, 0),
            ]);
            let packed = fields(
                [
                    (3, 1),
                    (16, 14),
                    (width, u64::from(object)),
                    (32, 7),
                    (4, 11),
                    (12, tree.len() as u64),
                ]
                .into_iter()
                .chain(tree.into_iter().map(|byte| (8, u64::from(byte))))
                .chain([(3, 7)]),
            );
            let compressed = lz4_flex::block::compress(&packed);
            let route = message(
                "msgRoute",
                &[
                    &u16::MAX.to_le_bytes(),
                    &((compressed.len() + 4) as u16).to_le_bytes(),
                    &packet_type("netclones").to_le_bytes(),
                    &compressed,
                ],
            );
            client.peer_mut(peer).send(DATA_CHANNEL, &route)?;
            client.flush();
            Ok(())
        }

        for (extended, big) in [(false, false), (true, false), (false, true), (true, true)] {
            let local = Ipv4Addr::LOCALHOST;
            let socket = UdpSocket::bind((local, 0)).await?;
            let game_address = socket.local_addr()?;
            let listener = TcpListener::bind((local, 0)).await?;
            let http_address = listener.local_addr()?;
            let sessions = Sessions::new(2);
            let mut onesync = OneSync::for_test_with_id_width(2, extended);
            if big {
                onesync.enable_big_for_test();
            }
            let world = onesync.create_script_world();
            if extended {
                for _ in 0..128 {
                    onesync.grant(99, 64);
                }
            }
            let mut config = crate::config::ServerConfig::default();
            config.local_game = true;
            let app = crate::server::client::router(
                Some(sessions.clone()),
                http_address,
                Some(OneSyncSettings {
                    big,
                    extended_ids: extended,
                    population: false,
                }),
                watch::channel(Default::default()).1,
                StartupState::new(&config),
            );
            let http = tokio::spawn(async move {
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .await
            });
            let game = tokio::spawn(
                Transport::new(sessions)
                    .with_onesync(Some(onesync))
                    .run(socket, Discovery::new("OneSync", "", "", "2".to_owned(), 0)),
            );
            let first_init = admit(http_address, 42).await?;
            let second_init = admit(http_address, 43).await?;
            for init in [&first_init, &second_init] {
                assert_eq!(init["onesync"], true);
                assert_eq!(init["onesync_big"], big);
                assert_eq!(init["onesync_lh"], extended);
                assert_eq!(init["maxClients"], 2);
            }
            let (mut first, first_peer) =
                connect_client(game_address, first_init["token"].as_str().unwrap(), 42).await;
            let (_, response) = next_kind(&mut first, HANDSHAKE).await;
            assert!(
                read_message(response.data())
                    .unwrap()
                    .1
                    .starts_with(b" 1 -1 -1 128 ")
            );
            let (mut second, second_peer) =
                connect_client(game_address, second_init["token"].as_str().unwrap(), 43).await;
            let (_, response) = next_kind(&mut second, HANDSHAKE).await;
            assert!(
                read_message(response.data())
                    .unwrap()
                    .1
                    .starts_with(if big {
                        b" 2 -1 -1 128 "
                    } else {
                        b" 2 -1 -1 127 "
                    })
            );

            let first_object = if extended { 8193_u16 } else { 1 };
            let grant_size = if big { 4 } else { 64 };
            let second_object = first_object + grant_size;
            if big {
                for (client, id, name) in [(&mut first, 1, "Probe42"), (&mut second, 2, "Probe43")]
                {
                    let (_, event) = next_kind(client, packet_type("msgNetEvent")).await;
                    assert_slot_event(&event, b"onPlayerJoining\0", id, name, 128);
                }
            }
            let width = if extended { 16 } else { 13 };
            for (client, peer, object) in [
                (&mut first, first_peer, first_object),
                (&mut second, second_peer, second_object),
            ] {
                let (_, grant) = next_kind(client, packet_type("msgObjectIds")).await;
                let [low, high] = (object - 1).to_le_bytes();
                assert_eq!(
                    read_message(grant.data()).unwrap().1,
                    [1, 0, low, high, (grant_size - 1) as u8, 0]
                );
                send_player(client, peer, object, width)?;
                let (channel, ack) = next_kind(client, packet_type("msgPackedAcks")).await;
                assert_eq!(channel, DATA_CHANNEL);
                let bits = lz4_flex::block::decompress(&ack.data()[12..], 64)?;
                assert_eq!(
                    bits,
                    fields([(3, 1), (width, u64::from(object)), (16, 14), (3, 7)])
                );
                let events = world.events();
                let handle = events
                    .iter()
                    .find_map(|event| match event {
                        crate::server::WorldEvent::Creating(handle) => Some(*handle),
                        _ => None,
                    })
                    .context("missing player creation")?;
                assert_eq!(world.entity_for_handle(handle).unwrap().object_id, object);
                assert!(world.resolve_creation(handle, true));
            }

            if big {
                let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
                assert_slot_event(&event, b"onPlayerJoining\0", 2, "Probe43", 127);
            }

            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let (_, frame) = next_kind(&mut second, packet_type("msgPackedClones")).await;
                    let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384)?;
                    if read_bits(&bits, 67, 3) == 1 {
                        assert_eq!(read_bits(&bits, 70, width), u64::from(first_object));
                        assert_eq!(read_bits(&bits, 70 + width, 16), 1);
                        return Ok::<(), anyhow::Error>(());
                    }
                }
            })
            .await??;

            let model = 0xeb70_965f;
            let handle = world
                .spawn(model, crate::server::SpawnKind::Automobile, [0.0; 4], 0)
                .context("missing server spawn handle")?;
            let server_object = world.entity_for_handle(handle).unwrap().object_id;
            assert_eq!(server_object, if extended { 65_534 } else { 8191 });
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let (_, frame) = next_kind(&mut first, packet_type("msgPackedClones")).await;
                    let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384)?;
                    if read_bits(&bits, 67, 3) == 1
                        && read_bits(&bits, 70, width) == u64::from(server_object)
                    {
                        let entity_type = 70 + width + 16;
                        assert_eq!(read_bits(&bits, entity_type, 4), 0);
                        let payload = entity_type + 4 + 32 + 16 + 64 + 32 + 12;
                        assert_eq!(read_bits(&bits, payload, 32), u64::from(model));
                        return Ok::<(), anyhow::Error>(());
                    }
                }
            })
            .await??;
            if big {
                world.set_player_bucket(2, 9);
                let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
                assert_slot_event(&event, b"onPlayerDropped\0", 2, "Probe43", 127);
            }
            first
                .peer_mut(first_peer)
                .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
            first.flush();
            let (_, grant) = next_kind(&mut first, packet_type("msgObjectIds")).await;
            let ranges = read_message(grant.data()).unwrap().1;
            assert_eq!(ranges.len(), 6);
            assert_eq!(&ranges[4..], &[if big { 5 } else { 31 }, 0]);
            game.abort();
            http.abort();
        }
        Ok(())
    }

    #[tokio::test]
    async fn serves_player_commands_and_resource_events_between_two_enet_clients() -> Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;
        use tokio::sync::mpsc;

        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await?;
        let address = server.local_addr()?;
        let sessions = Sessions::new(2);
        let token_one = sessions
            .admit(local.into(), 42, "First".into())
            .map_err(anyhow::Error::msg)?;
        let token_two = sessions
            .admit(local.into(), 43, "Second".into())
            .map_err(anyhow::Error::msg)?;
        let (incoming, mut client_events) = mpsc::channel(16);
        let (server_events, outgoing) = mpsc::channel(16);
        let (command_tx, commands) = mpsc::channel(1);
        let (output_tx, output_rx) = mpsc::channel(1);

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        let probe = root.join("network_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(
            probe.join("probe.lua"),
            r#"
AddEventHandler('probe:private', function()
    TriggerClientEvent('probe:unexpected', -1)
end)

RegisterCommand('probe_command', function(source, args)
    print(('command from %d: %s'):format(source, args[1]))
end, false)

RegisterNetEvent('probe:receive')
AddEventHandler('probe:receive', function(...)
    local text, absent, value, trailing = ...
    assert(source == 1 and select('#', ...) == 4)
    assert(text == 'a\0b' and absent == nil and trailing == nil and value.ready == true)
    local requesting = source
    Wait(0)
    TriggerClientEvent('probe:target', 2, requesting, text, value.ready)
    TriggerClientEvent('probe:broadcast', -1, requesting)
end)

RegisterNetEvent('probe:latent', function(blob, absent, number)
    assert(source == 1 and blob == string.rep('a\0b', 1500) and absent == nil and number == 71)
    TriggerLatentClientEvent('probe:latent-return', 2, '1000000', blob, absent, number)
end)

RegisterNetEvent('probe:attempt-latent', function()
    Citizen.InvokeNative(0x70B35890, 'probe:latent-broadcast', '-1', '\145\1', 2, 0)
    TriggerClientEvent('probe:latent-barrier', source)
end)
"#,
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("network_probe".to_owned());
        let state = StartupState::new(&config);
        let mut scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            state.clone(),
            Some(sessions.clone()),
            Some(server_events),
            None,
        )?;
        let transport = tokio::spawn(
            Transport::new(sessions.clone())
                .with_onesync(Some(OneSync::for_test(2)))
                .with_script_events(Some(GameEvents {
                    incoming,
                    outgoing,
                    state: state.clone(),
                }))
                .with_commands(command_tx, output_rx)
                .run(server, Discovery::new("OneSync", "", "", "2".to_owned(), 0)),
        );

        let exercise = async {
            let (mut first, first_peer) = connect_client(address, &token_one, 42).await;
            next_kind(&mut first, HANDSHAKE).await;
            let (mut second, second_peer) = connect_client(address, &token_two, 43).await;
            next_kind(&mut second, HANDSHAKE).await;

            let command = b"probe_command \"two words\"";
            first.peer_mut(first_peer).send(
                GAME_CHANNEL,
                &message(
                    "msgServerCommand",
                    &[&(command.len() as u16).to_le_bytes(), command, &[0; 4]],
                ),
            )?;
            first.flush();
            let (event, payload) = next_probe_event(&mut first).await;
            assert_eq!(event, b"__cfx_internal:serverPrint");
            let (text,): (String,) = rmp_serde::from_slice(&payload)?;
            assert_eq!(text, "command from 1: two words\n");

            let args = b"\x94\xa3a\0b\xc0\x81\xa5ready\xc3\xc0";
            for (event, payload) in [
                (b"probe:private\0".as_slice(), b"\x90".as_slice()),
                (b"probe:receive\0".as_slice(), b"\x91\xd4\x0a\0".as_slice()),
                (b"probe:receive\0".as_slice(), args.as_slice()),
            ] {
                first.peer_mut(first_peer).send(
                    GAME_CHANNEL,
                    &message(
                        pistol::SERVER_EVENT,
                        &[&(event.len() as u16).to_le_bytes(), event, payload],
                    ),
                )?;
            }
            first.flush();

            let first_event = next_probe_event(&mut first).await;
            assert_eq!(first_event, (b"probe:broadcast".to_vec(), vec![0x91, 1]));
            let target_event = next_probe_event(&mut second).await;
            assert_eq!(
                target_event,
                (b"probe:target".to_vec(), b"\x93\x01\xa3a\0b\xc3".to_vec())
            );
            let second_event = next_probe_event(&mut second).await;
            assert_eq!(second_event, first_event);

            let name = b"probe:latent\0";
            let blob = "a\0b".repeat(1500);
            let arguments = (blob.as_str(), None::<bool>, 71_u8);
            let payload = rmp_serde::to_vec(&arguments)?;
            let encoded: Vec<_> = (name.len() as u16)
                .to_le_bytes()
                .into_iter()
                .chain(name.iter().chain(&payload).copied())
                .collect();
            let pieces = encoded.chunks(2047).collect::<Vec<_>>();
            let id = 81;
            let count = pieces.len() as u16;
            let latent_kind = packet_type(LatentVersion::V2.message());
            for index in [2, 2, 0, 1, 1] {
                let packet = latent_datagram(id, index, count, pieces[index as usize]);
                first.peer_mut(first_peer).send(GAME_CHANNEL, &packet)?;
                first.flush();
                let (channel, ack) = next_kind(&mut first, latent_kind).await;
                assert_eq!(channel, DATA_CHANNEL);
                assert_eq!(ack.data(), latent_datagram(id, index, count, &[]).data());
            }

            let mut outbound = vec![None; pieces.len()];
            let mut outgoing_id = None;
            while outbound.iter().any(Option::is_none) {
                let (channel, response) = next_kind(&mut second, latent_kind).await;
                assert_eq!(channel, DATA_CHANNEL);
                let response = response.data();
                let event_id = u64::from_le_bytes(response[4..12].try_into()?);
                assert_eq!(*outgoing_id.get_or_insert(event_id), event_id);
                let index = u16::from_le_bytes(response[12..14].try_into()?);
                assert_eq!(u16::from_le_bytes(response[14..16].try_into()?), count);
                outbound[index as usize] = Some(response[16..].to_vec());
                if index + 1 != count {
                    second
                        .peer_mut(second_peer)
                        .send(GAME_CHANNEL, &latent_datagram(event_id, index, count, &[]))?;
                    second.flush();
                }
            }
            let outbound: Vec<_> = outbound.into_iter().flatten().flatten().collect();
            let reply_name = b"probe:latent-return";
            assert_eq!(
                usize::from(u16::from_le_bytes(outbound[..2].try_into()?)),
                reply_name.len()
            );
            assert_eq!(&outbound[2..2 + reply_name.len()], reply_name);
            let reply: (String, Option<bool>, u8) =
                rmp_serde::from_slice(&outbound[2 + reply_name.len()..])?;
            assert_eq!(reply, (blob, None, 71));

            second
                .peer_mut(second_peer)
                .send(GAME_CHANNEL, &message("msgIQuit", &[]))?;
            second.flush();
            tokio::time::timeout(Duration::from_secs(3), async {
                while sessions.has_player(2) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await?;
            let replacement_token = sessions
                .admit(local.into(), 44, "Replacement".into())
                .map_err(anyhow::Error::msg)?;
            let (mut replacement, replacement_peer) =
                connect_client(address, &replacement_token, 44).await;
            let (_, handshake) = next_kind(&mut replacement, HANDSHAKE).await;
            assert!(handshake.data()[4..].starts_with(b" 3 -1 -1 127 "));
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(300),
                    next_kind(&mut replacement, latent_kind)
                )
                .await
                .is_err()
            );

            StartupState::write(&state).set_convar(b"sv_enableNetEventReassembly", b"false");
            let ask = b"probe:attempt-latent\0";
            let ask_packet = message(
                pistol::SERVER_EVENT,
                &[&(ask.len() as u16).to_le_bytes(), ask, b"\x90"],
            );
            first
                .peer_mut(first_peer)
                .send(GAME_CHANNEL, &latent_datagram(90, 0, 1, b"\x01\0a\x90"))?;
            first.peer_mut(first_peer).send(GAME_CHANNEL, &ask_packet)?;
            first.flush();
            assert_eq!(
                next_probe_event(&mut first).await,
                (b"probe:latent-barrier".to_vec(), b"\x90".to_vec())
            );
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(100),
                    next_kind(&mut first, latent_kind)
                )
                .await
                .is_err()
            );
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(100),
                    next_kind(&mut replacement, latent_kind)
                )
                .await
                .is_err()
            );

            StartupState::write(&state).set_convar(b"sv_enableNetEventReassembly", b"true");
            first.peer_mut(first_peer).send(GAME_CHANNEL, &ask_packet)?;
            first.flush();
            let (_, first_broadcast) = next_kind(&mut first, latent_kind).await;
            let (_, second_broadcast) = next_kind(&mut replacement, latent_kind).await;
            assert_eq!(first_broadcast.data(), second_broadcast.data());
            let broadcast = first_broadcast.data();
            let name = b"probe:latent-broadcast";
            assert_eq!(broadcast[16..18], (name.len() as u16).to_le_bytes());
            assert_eq!(&broadcast[18..18 + name.len()], name);
            assert_eq!(&broadcast[18 + name.len()..], b"\x91\x01");
            let broadcast_id = u64::from_le_bytes(broadcast[4..12].try_into()?);
            for (client, peer) in [
                (&mut first, first_peer),
                (&mut replacement, replacement_peer),
            ] {
                client
                    .peer_mut(peer)
                    .send(GAME_CHANNEL, &latent_datagram(broadcast_id, 0, 1, &[]))?;
                client.flush();
            }
            Ok::<(), anyhow::Error>(())
        };

        tokio::select! {
            result = exercise => result?,
            _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
        }
        transport.abort();
        Ok(())
    }

    fn latent_datagram(id: u64, index: u16, count: u16, data: &[u8]) -> Packet {
        message(
            LatentVersion::V2.message(),
            &[
                &id.to_le_bytes(),
                &index.to_le_bytes(),
                &count.to_le_bytes(),
                data,
            ],
        )
    }

    async fn next_probe_event(client: &mut Host<StdUdpSocket>) -> (Vec<u8>, Vec<u8>) {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, message) = read_message(packet.data()).unwrap();
            let (event, payload) = split_client_event(&message[2..]).unwrap();
            if event.starts_with(b"probe:") || event == b"__cfx_internal:serverPrint" {
                assert_eq!(&message[..2], &u16::MAX.to_le_bytes());
                return (event.to_vec(), payload.to_vec());
            }
        }
    }

    #[tokio::test]
    async fn applies_admitted_v2_state_bag_writes_through_lua_and_replicates_them() -> Result<()> {
        for big in [false, true] {
            check_player_bag_delivery(big).await?;
        }
        Ok(())
    }

    async fn check_player_bag_delivery(big: bool) -> Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
            server::ScriptWorld,
        };
        use std::fs;

        let local = Ipv4Addr::LOCALHOST;
        let socket = UdpSocket::bind((local, 0)).await?;
        let address = socket.local_addr()?;
        let sessions = Sessions::new(1);
        let token = sessions
            .admit(local.into(), 42, "First".into())
            .map_err(anyhow::Error::msg)?;
        let (incoming, mut client_events) = mpsc::channel(16);
        let (server_events, outgoing) = mpsc::channel(16);
        let (_command_tx, commands) = mpsc::channel(1);
        let (output_tx, _output_rx) = mpsc::channel(1);
        let world = ScriptWorld::default();
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        let probe = root.join("state_bag_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(
            probe.join("probe.lua"),
            r#"
local function report(label)
    return function(bag, key, value, slot, replicated)
        TriggerClientEvent("probe:" .. label, 1, bag, key, value, slot, replicated, GetStateBagValue(bag, key))
    end
end

AddStateBagChangeHandler("key", nil, report("key"))
AddStateBagChangeHandler("key", "player:2", report("wrong-bag"))
AddStateBagChangeHandler("wrong-key", "player:1", report("wrong-key"))
AddStateBagChangeHandler(nil, "player:1", report("bag"))
"#,
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("state_bag_probe".to_owned());
        let mut scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            StartupState::new(&config),
            Some(sessions.clone()),
            Some(server_events),
            Some(world.clone()),
        )?;
        let mut onesync = OneSync::for_test(1);
        if big {
            onesync.enable_big_for_test();
        }
        let source_slot = if big { 2048_u16 } else { 128 };
        onesync.set_script_world(world.clone());
        let transport = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(onesync))
                .with_script_events(Some(GameEvents {
                    incoming,
                    outgoing,
                    state: StartupState::new(&config),
                }))
                .run(socket, Discovery::new("OneSync", "", "", "1".to_owned(), 0)),
        );
        let exercise = async {
            let (mut client, peer) = connect_client(address, &token, 42).await;
            next_kind(&mut client, HANDSHAKE).await;
            for (kind, body) in [
                (
                    state_bag_ingress::LEGACY,
                    &b"\x00\x09player:1\0\x00\x04key\0\xc3"[..],
                ),
                (state_bag_ingress::V2, &b"\x06\x00global\x03\x00key\xc3"[..]),
                (
                    state_bag_ingress::V2,
                    &b"\x08\x00player:2\x03\x00key\xc3"[..],
                ),
                (
                    state_bag_ingress::V2,
                    &b"\x08\x00player:1\x03\x00key\xc1"[..],
                ),
                (
                    state_bag_ingress::V2,
                    &b"\x08\x00player:1\x03\x00key\xc4\x03a\0b"[..],
                ),
            ] {
                client
                    .peer_mut(peer)
                    .send(DATA_CHANNEL, &message(kind, &[body]))?;
            }
            client.flush();
            let (event, payload) = next_probe_event(&mut client).await;
            assert_eq!(event, b"probe:key");
            let (event, bag_payload) = next_probe_event(&mut client).await;
            assert_eq!(event, b"probe:bag");
            assert_eq!(bag_payload, payload);
            let fields: (String, String, String, u16, bool, Option<String>) =
                rmp_serde::from_slice(&payload)?;
            assert_eq!(
                fields,
                (
                    "player:1".into(),
                    "key".into(),
                    "a\0b".into(),
                    source_slot,
                    true,
                    None
                )
            );
            if big {
                let (channel, packet) =
                    next_kind(&mut client, packet_type(state_bag_ingress::LEGACY)).await;
                assert_eq!(channel, DATA_CHANNEL);
                assert_eq!(
                    read_message(packet.data()).unwrap().1,
                    b"\x00\x09player:1\0\x00\x04key\0\xc4\x03a\0b"
                );
            } else {
                let update = next_kind(&mut client, packet_type(state_bag_ingress::LEGACY));
                assert!(
                    tokio::time::timeout(Duration::from_millis(150), update)
                        .await
                        .is_err()
                );
            }
            assert_eq!(world.state_bag_value(b"global", b"key"), None);
            assert_eq!(world.state_bag_value(b"player:2", b"key"), None);

            client.peer_mut(peer).send(
                DATA_CHANNEL,
                &message(state_bag_ingress::V2, &[b"\x08\x00player:1\x03\x00key\xc0"]),
            )?;
            client.flush();
            let (event, payload) = next_probe_event(&mut client).await;
            assert_eq!(event, b"probe:key");
            let (event, bag_payload) = next_probe_event(&mut client).await;
            assert_eq!(event, b"probe:bag");
            assert_eq!(bag_payload, payload);
            let fields: (String, String, Option<String>, u16, bool, String) =
                rmp_serde::from_slice(&payload)?;
            assert_eq!(
                fields,
                (
                    "player:1".into(),
                    "key".into(),
                    None,
                    source_slot,
                    true,
                    "a\0b".into()
                )
            );
            if big {
                let (_, packet) =
                    next_kind(&mut client, packet_type(state_bag_ingress::LEGACY)).await;
                assert_eq!(
                    read_message(packet.data()).unwrap().1,
                    b"\x00\x09player:1\0\x00\x04key\0\xc0"
                );
            } else {
                let update = next_kind(&mut client, packet_type(state_bag_ingress::LEGACY));
                assert!(
                    tokio::time::timeout(Duration::from_millis(150), update)
                        .await
                        .is_err()
                );
            }
            Ok::<(), anyhow::Error>(())
        };
        tokio::select! {
            result = exercise => result?,
            _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
        }
        transport.abort();
        Ok(())
    }

    #[tokio::test]
    async fn dispatches_cancellable_game_events_to_lua_before_forwarding() -> Result<()> {
        use crate::{
            config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime,
            server::ScriptWorld,
        };
        use lz4_flex::block::{compress, decompress};
        use std::fs;

        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await?;
        let address = server.local_addr()?;
        let sessions = Sessions::new(3);
        let tokens = (1..=3)
            .map(|guid| sessions.admit(local.into(), guid, format!("Client {guid}")))
            .collect::<Result<Vec<_>, _>>()
            .map_err(anyhow::Error::msg)?;
        let world = ScriptWorld::default();
        let mut onesync = OneSync::for_test(3);
        onesync.set_script_world(world.clone());
        let (incoming, mut client_events) = mpsc::channel(16);
        let (server_events, outgoing) = mpsc::channel(16);
        let (_command_tx, commands) = mpsc::channel(1);
        let (output_tx, _output_rx) = mpsc::channel(1);
        let directory = tempfile::tempdir()?;
        let probe = directory.path().join("game_event_probe");
        fs::create_dir(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(
            probe.join("probe.lua"),
            r#"
AddEventHandler('vehicleComponentControlEvent', function(sender, data)
    assert(sender == '1' and source == '')
    assert(data.vehicleGlobalId == 153 and data.pedGlobalId == 284)
    if data.componentIndex == 7 then
        assert(not data.request and not data.componentIsSeat and data.pedInSeat == 0)
        CancelEvent()
    else
        assert(data.componentIndex == 4 and data.request and data.componentIsSeat and data.pedInSeat == 456)
    end
    TriggerClientEvent('probe:request', 1, data.componentIndex)
end)

AddEventHandler('vehicleComponentControlReply', function(sender, data)
    assert(sender == '2' and source == '')
    assert(data.isGranted and data.componentIsSeat and data.pedGlobalId == 284)
    TriggerClientEvent('probe:reply', 2, data.pedGlobalId)
end)
"#,
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("game_event_probe".into());
        let state = StartupState::new(&config);
        let mut scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(directory.path())?,
            &config,
            state.clone(),
            Some(sessions.clone()),
            Some(server_events),
            Some(world.clone()),
        )?;
        let transport = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(onesync))
                .with_script_events(Some(GameEvents {
                    incoming,
                    outgoing,
                    state: state.clone(),
                }))
                .run(server, Discovery::new("OneSync", "", "", "3".into(), 0)),
        );

        let exercise = async {
            let (mut first, first_peer) = connect_client(address, &tokens[0], 1).await;
            let (mut second, second_peer) = connect_client(address, &tokens[1], 2).await;
            let (mut third, _) = connect_client(address, &tokens[2], 3).await;
            for client in [&mut first, &mut second, &mut third] {
                next_kind(client, HANDSHAKE).await;
            }
            world.set_player_bucket(3, 5);
            for (client, peer, slot) in [(&mut first, first_peer, 0), (&mut second, second_peer, 1)]
            {
                let mut records = [
                    160, 0, 0, 6, 88, 0, 0, 0, 4, 128, 7, 0, 4, 0, 0, 0, 2, 192, 16, 0, 185, 0, 3,
                    128,
                ];
                records[11] = slot;
                let mut net_clones = packet_type("netclones").to_le_bytes().to_vec();
                net_clones.extend(compress(&records));
                let packet = message(
                    "msgRoute",
                    &[
                        &u16::MAX.to_le_bytes(),
                        &(net_clones.len() as u16).to_le_bytes(),
                        &net_clones,
                    ],
                );
                client.peer_mut(peer).send(DATA_CHANNEL, &packet)?;
                client.flush();
            }
            for client in [&mut first, &mut second] {
                loop {
                    let (_, packet) = next_kind(client, packet_type("msgPackedClones")).await;
                    let records = decompress(&packet.data()[12..], 16_384)?;
                    if (records[8] >> 2) & 7 == 1 {
                        break;
                    }
                }
            }

            let game_kind = packet_type(GAME_EVENT_MESSAGE);
            let targets = &[3, 2, 0, 2, 0, 3, 0];
            let vehicle_kind = "VEHICLE_COMPONENT_CONTROL_EVENT";
            let denied = game_datagram(targets, vehicle_kind, 70, false, &[4, 200, 71, 14, 0]);
            first.peer_mut(first_peer).send(DATA_CHANNEL, &denied)?;
            first.flush();
            assert_eq!(
                next_probe_event(&mut first).await,
                (b"probe:request".to_vec(), b"\x91\x07".to_vec())
            );
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(100),
                    next_kind(&mut second, game_kind)
                )
                .await
                .is_err()
            );

            let allowed =
                game_datagram(targets, vehicle_kind, 71, false, &[4, 200, 71, 9, 135, 32]);
            first.peer_mut(first_peer).send(DATA_CHANNEL, &allowed)?;
            first.flush();
            assert_eq!(
                next_probe_event(&mut first).await,
                (b"probe:request".to_vec(), b"\x91\x04".to_vec())
            );
            let (channel, forwarded) = next_kind(&mut second, game_kind).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert_eq!(&forwarded.data()[4..6], &1_u16.to_le_bytes());
            assert_eq!(&forwarded.data()[6..], &allowed.data()[11..]);
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(100),
                    next_kind(&mut second, game_kind)
                )
                .await
                .is_err()
            );
            assert!(
                tokio::time::timeout(Duration::from_millis(100), next_kind(&mut third, game_kind))
                    .await
                    .is_err()
            );

            let reply = game_datagram(&[1, 1, 0], vehicle_kind, 71, true, &[194, 56]);
            second.peer_mut(second_peer).send(DATA_CHANNEL, &reply)?;
            second.flush();
            let (name, args) = next_probe_event(&mut second).await;
            assert_eq!(name, b"probe:reply");
            assert_eq!(rmp_serde::from_slice::<(u16,)>(&args)?, (284,));
            let (_, forwarded) = next_kind(&mut first, game_kind).await;
            assert_eq!(&forwarded.data()[4..6], &2_u16.to_le_bytes());
            assert_eq!(&forwarded.data()[6..], &reply.data()[7..]);

            let sound = game_datagram(&[1, 2, 0], "NETWORK_PLAY_SOUND_EVENT", 72, false, &[]);
            StartupState::write(&state).set_convar(b"sv_enableNetworkedSounds", b"false");
            first.peer_mut(first_peer).send(DATA_CHANNEL, &sound)?;
            first.flush();
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(100),
                    next_kind(&mut second, game_kind)
                )
                .await
                .is_err()
            );
            StartupState::write(&state).set_convar(b"sv_enableNetworkedSounds", b"true");
            first.peer_mut(first_peer).send(DATA_CHANNEL, &sound)?;
            first.flush();
            let (_, forwarded) = next_kind(&mut second, game_kind).await;
            assert_eq!(&forwarded.data()[6..], &sound.data()[7..]);
            Ok::<(), anyhow::Error>(())
        };
        tokio::select! {
            result = tokio::time::timeout(Duration::from_secs(8), exercise) => result??,
            _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
        }
        transport.abort();
        Ok(())
    }

    fn game_datagram(targets: &[u8], name: &str, id: u16, reply: bool, data: &[u8]) -> Packet {
        message(
            GAME_EVENT_MESSAGE,
            &[
                targets,
                &packet_type(name).to_le_bytes(),
                &id.to_le_bytes(),
                &[u8::from(reply)],
                data,
            ],
        )
    }

    #[tokio::test]
    async fn routes_between_two_real_enet_peers_and_allows_host_migration() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::new(2);
        let first_token = sessions.admit(local.into(), 42, "First".into()).unwrap();
        let second_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
        let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
            server,
            Discovery::new("Test", "Test", "Test", "2".into(), 0),
        ));

        let (mut first, first_peer) = connect_client(server_address, &first_token, 42).await;
        let (channel, first_handshake) = next_kind(&mut first, HANDSHAKE).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(first_handshake.data(), b"\x01\0\0\0 1 -1 -1 -1 -1");
        let (channel, frame) = next_kind(&mut first, packet_type("msgFrame")).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(read_message(frame.data()).unwrap().1, &[0; 6]);
        for _ in 0..2 {
            let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
            assert_player_event(&event, b"onPlayerJoining\0", 1, "First");
        }
        let (mut second, second_peer) = connect_client(server_address, &second_token, 43).await;
        second
            .peer_mut(second_peer)
            .send(DATA_CHANNEL, &message("msgEnd", &[]))
            .unwrap();
        assert_waiting(&mut second).await;
        assert_eq!(sessions.connected_players(), [(1, "First".into())]);
        assert_eq!(sessions.legacy_host_id(), None);

        claim_host(&mut first, first_peer, 123);
        assert_host_change(&mut first, 1, 123).await;
        assert_eq!(sessions.legacy_host_id(), Some(1));
        let (channel, second_handshake) = next_kind(&mut second, HANDSHAKE).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(second_handshake.data(), b"\x01\0\0\0 2 1 123 -1 -1");
        let (_, second_event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
        assert_player_event(&second_event, b"onPlayerJoining\0", 2, "Second");
        let (_, first_announcement) = next_kind(&mut second, packet_type("msgNetEvent")).await;
        assert_player_event(&first_announcement, b"onPlayerJoining\0", 2, "Second");
        let mut known_ids = Vec::new();
        for _ in 0..2 {
            let (_, event) = next_kind(&mut second, packet_type("msgNetEvent")).await;
            let body = read_message(event.data()).unwrap().1;
            let id = rmp_serde::from_slice::<(u16, String, u32)>(&body[20..])
                .unwrap()
                .0;
            let name = if id == 1 { "First" } else { "Second" };
            assert_player_event(&event, b"onPlayerJoining\0", id, name);
            known_ids.push(id);
        }
        known_ids.sort_unstable();
        assert_eq!(known_ids, [1, 2]);

        for (destination, payload) in [
            (1, b"no loopback".as_slice()),
            (999, b"no broadcast".as_slice()),
            (2, b"".as_slice()),
            (2, b"live".as_slice()),
        ] {
            let request = message(
                "msgRoute",
                &[&u16::to_le_bytes(destination), &[255, 255], payload],
            );
            first
                .peer_mut(first_peer)
                .send(DATA_CHANNEL, &request)
                .unwrap();
        }
        first.flush();
        let (channel, routed) = next_kind(&mut second, packet_type("msgRoute")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(read_message(routed.data()).unwrap().1, b"\x01\0\x04\0live");
        second
            .peer_mut(second_peer)
            .send(
                DATA_CHANNEL,
                &message("msgRoute", &[&1_u16.to_le_bytes(), &[0, 0], b"back"]),
            )
            .unwrap();
        second.flush();
        let (channel, routed) = next_kind(&mut first, packet_type("msgRoute")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(read_message(routed.data()).unwrap().1, b"\x02\0\x04\0back");

        first
            .peer_mut(first_peer)
            .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
            .unwrap();
        first.flush();
        assert_host_change(&mut second, u16::MAX, u32::from(u16::MAX)).await;
        assert_eq!(sessions.legacy_host_id(), None);
        let (channel, event) = next_kind(&mut second, packet_type("msgNetEvent")).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_player_event(&event, b"onPlayerDropped\0", 1, "First");
        assert!(!sessions.authorizes_http(local.into(), &first_token));
        assert!(sessions.authorizes_http(local.into(), &second_token));

        claim_host(&mut second, second_peer, 456);
        assert_host_change(&mut second, 2, 456).await;
        assert_eq!(sessions.legacy_host_id(), Some(2));

        server_task.abort();
        assert!(server_task.await.unwrap_err().is_cancelled());
        assert_eq!(sessions.legacy_host_id(), None);
    }

    #[tokio::test]
    async fn promotes_waiters_in_order_when_the_first_peer_quits_before_election() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::new(3);
        let first_token = sessions.admit(local.into(), 42, "First".into()).unwrap();
        let second_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
        let third_token = sessions.admit(local.into(), 44, "Third".into()).unwrap();
        let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
            server,
            Discovery::new("Test", "Test", "Test", "3".into(), 0),
        ));

        let (mut first, first_peer) = connect_client(server_address, &first_token, 42).await;
        next_kind(&mut first, HANDSHAKE).await;
        let (mut second, second_peer) = connect_client(server_address, &second_token, 43).await;
        assert_waiting(&mut second).await;
        let (mut third, _) = connect_client(server_address, &third_token, 44).await;
        assert_waiting(&mut third).await;

        first
            .peer_mut(first_peer)
            .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
            .unwrap();
        first.flush();
        let (channel, handshake) = next_kind(&mut second, HANDSHAKE).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(handshake.data(), b"\x01\0\0\0 2 -1 -1 -1 -1");
        assert_waiting(&mut third).await;
        assert!(!sessions.authorizes_http(local.into(), &first_token));
        assert_eq!(sessions.connected_players(), [(2, "Second".into())]);

        claim_host(&mut second, second_peer, 456);
        let (channel, handshake) = next_kind(&mut third, HANDSHAKE).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(handshake.data(), b"\x01\0\0\0 3 2 456 -1 -1");

        server_task.abort();
        assert!(server_task.await.unwrap_err().is_cancelled());
    }

    #[test]
    fn rejects_other_initial_commands_and_duplicate_admission_fields() {
        let hash = 0x1234_abcd_u32;
        let mut packet = vec![0; 4 + ENET_CONNECT_LENGTH];
        packet[..2].copy_from_slice(&ENET_INITIAL_HEADER.to_be_bytes());
        packet[4] = ENET_CONNECT_COMMAND;
        let token_start = packet.len() - 4;
        packet[token_start..].copy_from_slice(&hash.to_be_bytes());
        assert_eq!(
            initial_connect_hash(ENET_INITIAL_HEADER, &packet),
            Some(hash)
        );
        assert_eq!(initial_connect_hash(0x0fff, &packet), None);
        packet.push(0);
        assert_eq!(initial_connect_hash(ENET_INITIAL_HEADER, &packet), None);
        assert_eq!(
            connect_fields(b"token=abc&guid=42"),
            Some(("42".into(), "abc".into()))
        );
        assert_eq!(connect_fields(b"token=abc&guid=42&token=def"), None);
    }
}
