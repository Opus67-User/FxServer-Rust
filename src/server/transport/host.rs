mod admission;
mod blips;
mod events;
mod legacy;
mod replication;

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    net::SocketAddr,
    sync::Arc,
    task::Poll,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, Peer, PeerID, Socket};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval},
};

use crate::{
    SERVER_START,
    config::StartupState,
    scripting::CommandRequest,
    server::{
        discovery::Discovery,
        latent_events::{LatentPeer, Version as LatentVersion},
        onesync::{
            OneSync, pistol,
            state_bags::{SentBags, ingress as state_bag_ingress},
        },
        script_events::{
            EntityRpc, EventBudget, EventLimits, GameEventBudget, GameEvents, IncomingEvent,
            PlayerDrop,
        },
        sessions::{PeerStatistics, PlayerSnapshot, Sessions},
    },
};

use super::{
    ReplicatedConvars, Transport,
    packets::{
        DATA_CHANNEL, GAME_CHANNEL, HANDSHAKE, client_event, message, packet_type, read_command,
        read_message,
    },
    socket::GameSocket,
};
use blips::BlipPackets;

const TRANSPORT_TRACE: &str = "FXSERVER_RUST_LOG_TRANSPORT";
const CLIENT_DROP_RESOURCE: &str = "__cfx_internal:client";
const SERVICE_INTERVAL: Duration = Duration::from_millis(20);
const SERVICE_BUDGET: usize = 64;
const MAX_DATAGRAM_BATCH: usize = 256;

impl Transport {
    pub(in crate::server) async fn run_many(
        mut self,
        sockets: Vec<UdpSocket>,
        discovery: Discovery,
        mut shutdown: watch::Receiver<Option<String>>,
        ready: impl FnOnce(),
    ) -> Result<()> {
        for socket in &sockets {
            let socket = socket2::SockRef::from(socket);
            let target = usize::from(self.sessions.capacity())
                .saturating_mul(4096)
                .min(4 * 1024 * 1024);
            if socket
                .recv_buffer_size()
                .is_ok_and(|current| current < target)
            {
                let _ = socket.set_recv_buffer_size(target);
            }
        }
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
        ready();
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
            let mut flush = false;
            for _ in 0..SERVICE_BUDGET {
                let Some(event) = game
                    .script_events
                    .as_mut()
                    .and_then(|events| events.outgoing.try_recv().ok())
                else {
                    break;
                };
                game.send_server_event(event);
                flush = true;
            }
            if let Some(output) = self.command_output.as_mut() {
                for _ in 0..SERVICE_BUDGET {
                    let Ok((player, text)) = output.try_recv() else {
                        break;
                    };
                    game.send_command_print(&player, &text);
                    flush = true;
                }
            }
            if let Some(changes) = self.resource_changes.as_mut() {
                while let Ok(change) = changes.try_recv() {
                    let kind = if change.started {
                        "msgResStart"
                    } else {
                        "msgResStop"
                    };
                    game.broadcast(&message(kind, &[change.name.as_bytes()]));
                    flush = true;
                }
            }
            if flush {
                game.host.flush();
            }
        }
    }
}

struct GameHost {
    host: Host<GameSocket>,
    peers: HashMap<PeerID, GamePeer>,
    player_peers: HashMap<u16, PeerID>,
    sessions: Sessions,
    onesync: Option<OneSync>,
    script_events: Option<GameEvents>,
    reliable_limits: Option<EventLimits>,
    host_player: Option<HostPlayer>,
    waiting_order: VecDeque<PeerID>,
    pending_drops: VecDeque<PlayerDrop>,
    deferred_game_events: VecDeque<IncomingEvent>,
    game_event_overflow: u64,
    deferred_entity_rpcs: BTreeMap<i32, Vec<EntityRpc>>,
    blip_replays: BTreeMap<u32, BlipReplay>,
    pending_blips: BTreeMap<u32, i32>,
    commands: Option<mpsc::Sender<CommandRequest>>,
    convars: Option<ReplicatedConvars>,
    trace_enabled: bool,
    next_latent_event: u64,
    latent_cursor: usize,
    next_replica: PeerID,
    replica_order: Vec<PeerID>,
    last_latent_tick: Instant,
}

#[derive(Default)]

struct BlipReplay {
    creation: Option<BlipPackets>,
    sprite: Option<BlipPackets>,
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
        let peer_limit = usize::from(sessions.capacity())
            .max(64)
            .saturating_mul(sockets.len())
            .min(rusty_enet::consts::PROTOCOL_MAXIMUM_PEER_ID as usize);
        let host = Host::new(
            GameSocket::new(sockets, discovery, sessions.clone()),
            HostSettings {
                peer_limit,
                channel_limit: 2,
                time: Box::new(|| SERVER_START.elapsed()),
                ..HostSettings::default()
            },
        )
        .context("could not initialize ENet game transport")?;
        Ok(Self {
            host,
            peers: HashMap::new(),
            player_peers: HashMap::new(),
            sessions,
            onesync,
            script_events,
            reliable_limits: None,
            host_player: None,
            waiting_order: VecDeque::new(),
            pending_drops: VecDeque::new(),
            deferred_game_events: VecDeque::new(),
            game_event_overflow: 0,
            deferred_entity_rpcs: BTreeMap::new(),
            blip_replays: BTreeMap::new(),
            pending_blips: BTreeMap::new(),
            commands,
            convars,
            trace_enabled: std::env::var(TRANSPORT_TRACE).is_ok_and(|value| value == "1"),
            next_latent_event: 0,
            latent_cursor: 0,
            next_replica: PeerID(0),
            replica_order: Vec::new(),
            last_latent_tick: Instant::now(),
        })
    }

    fn service(&mut self) -> Result<()> {
        let batch = self.peers.len().clamp(SERVICE_BUDGET, MAX_DATAGRAM_BATCH);
        self.host.socket_mut().receive_budget = batch;
        self.update_player_administration();
        for _ in 0..batch {
            let Some(event) = self.host.service().context("ENet game transport failed")? else {
                break;
            };
            match event.no_ref() {
                EventNoRef::Connect { peer, data } => {
                    let Some(address) = self.host.peer(peer).address() else {
                        continue;
                    };
                    if self.peers.contains_key(&peer) {
                        self.remove(peer, "Disconnected.", CLIENT_DROP_RESOURCE, 2);
                    }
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
        self.flush_game_events();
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
        let Some(&peer) = self.player_peers.get(&id) else {
            return;
        };
        let args = rmp_serde::to_vec(&(text,)).expect("console output serializes to MessagePack");
        let event = client_event(b"__cfx_internal:serverPrint\0", &args);
        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &event);
    }

    fn broadcast(&mut self, packet: &Packet) {
        for (&recipient, state) in &self.peers {
            if state.player.is_some() {
                let _ = self.host.peer_mut(recipient).send(GAME_CHANNEL, packet);
            }
        }
    }
}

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
