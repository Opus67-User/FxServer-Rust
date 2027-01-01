use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rusty_enet::PeerID;
use tokio::sync::mpsc::error::TrySendError;

use crate::{
    config::StartupState,
    server::{
        latent_events::{Receive as LatentReceive, Version as LatentVersion, outgoing_payload},
        onesync::{GAME_EVENT_MESSAGE, RpcTarget, ShotThroughWall},
        script_events::{
            ClientEvent, EntityRpc, EventLimits, GameEventRelay, IncomingEvent,
            ResourceEventDecision, ServerEvent, split_client_event,
        },
        sessions::PlayerSnapshot,
    },
};

use super::{GameHost, GamePeer, drop_reason};
use crate::server::transport::packets::{DATA_CHANNEL, GAME_CHANNEL, client_event, message};

const MAX_DEFERRED_ENTITIES: usize = 1024;
const MAX_DEFERRED_RPCS_PER_ENTITY: usize = 256;
const MAX_DEFERRED_SCRIPT_EVENTS: usize = 4096;
const MAX_SILENCE: Duration = Duration::from_millis(500);

impl GameHost {
    pub(super) async fn next_server_event(&mut self) -> Option<ServerEvent> {
        match &mut self.script_events {
            Some(events) => events.outgoing.recv().await,
            None => std::future::pending().await,
        }
    }

    pub(super) fn send_server_event(&mut self, event: ServerEvent) {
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
            ServerEvent::Disconnect(player) => {
                if let Some(&peer) = self.player_peers.get(&player) {
                    self.host.peer_mut(peer).disconnect(0);
                }
                return;
            }
            ServerEvent::CreateEntity(rpc) => {
                (rpc.target, message("msgRpcNative", &[&rpc.encode()]))
            }
        };
        if let Some(id) = target {
            if let Some(&peer) = self.player_peers.get(&id) {
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
            }
        } else {
            self.broadcast(&packet);
        }
    }

    pub(super) fn send_entity_rpc(&mut self, rpc: EntityRpc) {
        if self.queue_entity_rpc(rpc) {
            self.host.flush();
        }
    }

    fn queue_entity_rpc(&mut self, rpc: EntityRpc) -> bool {
        let Some(target) = self
            .onesync
            .as_ref()
            .and_then(|sync| sync.rpc_target(rpc.handle))
        else {
            return false;
        };
        let RpcTarget::Peer { owner, context } = target else {
            if self.deferred_entity_rpcs.len() < MAX_DEFERRED_ENTITIES
                || self.deferred_entity_rpcs.contains_key(&rpc.handle)
            {
                let pending = self.deferred_entity_rpcs.entry(rpc.handle).or_default();
                if pending.len() < MAX_DEFERRED_RPCS_PER_ENTITY {
                    pending.push(rpc);
                }
            }
            return false;
        };
        if let Some(&peer) = self.player_peers.get(&owner) {
            let body = rpc.operation.encode(rpc.resource, context);
            let packet = message("msgRpcNative", &[&body]);
            let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
            return true;
        }
        false
    }

    pub(super) fn receive_server_event(&mut self, peer: PeerID, source: u16, body: &[u8]) {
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
                self.reject_with_reason(
                    peer,
                    "Reliable network event overflow.",
                    drop_reason::NET_EVENT_RATE_LIMIT,
                );
                return;
            }
            ResourceEventDecision::ByteLimit => {
                let name = String::from_utf8_lossy(name);
                self.reject_with_reason(
                    peer,
                    &format!("Reliable network event size overflow: {name}"),
                    drop_reason::NET_EVENT_RATE_LIMIT,
                );
                return;
            }
        }
        if name == b"rust_client:camera" {
            if let Some(sync) = self.onesync.as_mut() {
                sync.report_camera(source, payload);
            }
            return;
        }
        if name == b"rust_client:shot" {
            if let Some(sync) = self.onesync.as_mut() {
                sync.report_shot(source);
            }
            return;
        }
        if name == b"rust_client:ready" {
            if let Some(sync) = &self.onesync {
                let fog = super::replication::fog_status(sync.fog_enabled());
                if !std::mem::replace(&mut state.managed_blips, true) {
                    self.replay_blips(peer);
                }
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &fog);
            }
            return;
        }
        self.queue_script_event(IncomingEvent::Resource(ClientEvent {
            source,
            name: name.to_vec(),
            payload: payload.to_vec(),
        }));
    }

    pub(super) fn latent_events_enabled(&self) -> bool {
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
        if let Some(target) = target {
            if let Some(peer) = self.player_peers.get(&target)
                && let Some(state) = self.peers.get_mut(peer)
                && state
                    .player
                    .as_ref()
                    .is_some_and(|player| player.id == target)
            {
                queue_for(state, name, id, bytes, bps, now);
            }
            return;
        }
        for state in self.peers.values_mut() {
            if state.player.is_some() {
                queue_for(state, name, id, Arc::clone(&bytes), bps, now);
            }
        }
    }

    pub(super) fn receive_latent_event(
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
        let received = state.latent.receive(&settings, version, body, now);
        if let Some(mut report) = state.latent.take_acknowledgement_report() {
            report["client"] = source.into();
            let line = format_args!("latent_ack_diagnostic {report}");
            crate::console::line("net", line, false);
        }
        match received {
            LatentReceive::Ignored => {}
            LatentReceive::Overflow(reason) => {
                drop(settings);
                self.reject_with_reason(peer, reason, drop_reason::LATENT_NET_EVENT_RATE_LIMIT);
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
                        self.queue_script_event(IncomingEvent::Resource(ClientEvent {
                            source,
                            name,
                            payload,
                        }));
                    }
                    ResourceEventDecision::Flood => {
                        self.reject_with_reason(
                            peer,
                            "Unreliable network event overflow.",
                            drop_reason::LATENT_NET_EVENT_RATE_LIMIT,
                        );
                    }
                    ResourceEventDecision::Throttle | ResourceEventDecision::ByteLimit => {}
                }
            }
        }
    }

    pub(super) fn route_game_event(&mut self, source: u16, body: &[u8]) {
        let Some(onesync) = &mut self.onesync else {
            return;
        };
        let Some(event) = onesync.read_game_event(source, body) else {
            return;
        };
        if onesync.takes_decoy_hit(source, &event) {
            return;
        }
        let config = self
            .script_events
            .as_ref()
            .map(|events| StartupState::read(&events.state));
        if !event.enabled(config.as_deref())
            || onesync.blocks_weapon(source, &event, config.as_deref())
            || !onesync.allows_scene_event(source, &event)
        {
            return;
        }
        let Some(sender) = self.sessions.connected_snapshot(source) else {
            return;
        };
        let (mut targets, mut hits, mut takeovers) = (Vec::new(), Vec::new(), Vec::new());
        let mut shots = Vec::new();
        for recipient in event.target_ids() {
            let Some(peer) = self.player_peers.get(&recipient) else {
                continue;
            };
            if !onesync.can_route_game_event(source, recipient, &event, config.as_deref()) {
                continue;
            }
            let Some(target) = self.sessions.connected_snapshot(recipient) else {
                continue;
            };
            let active = |peer: &GamePeer| peer.last_packet.elapsed() < MAX_SILENCE;
            if self.peers.get(peer).is_some_and(active) {
                shots.extend(onesync.shot_through_wall(source, recipient, &event));
            }
            if let Some(vehicle) = onesync.unseen_takeover(source, recipient, &event) {
                takeovers.push((target, vehicle));
            } else if let Some(hit) = onesync.unseen_hit(source, recipient, &event) {
                hits.push((target, hit));
            } else {
                targets.push(target);
            }
        }
        drop(config);
        for shot in shots {
            self.report_shot(sender.clone(), &shot);
        }
        let relay = GameEventRelay {
            source: sender,
            targets,
            hits,
            takeovers,
            name: event.name,
            event: event.event().to_vec(),
        };
        if self.script_events.is_some()
            && let Some((name, arguments)) = event.lua_callback(source)
        {
            self.queue_script_event(IncomingEvent::Game {
                name,
                arguments,
                relay,
            });
        } else {
            self.relay_game_event(relay);
        }
    }

    fn report_shot(&mut self, shooter: PlayerSnapshot, shot: &ShotThroughWall) {
        if shot.announce {
            let name = |id| {
                let name = self.sessions.player_name(u32::from(id)).unwrap_or_default();
                format!("{} ({id})", name.escape_debug())
            };
            crate::console::info!(
                "^3Shot check: {} hit {} through a wall from {} m, hit number {} this session.^7",
                name(shot.shooter),
                name(shot.victim),
                shot.distance,
                shot.count
            );
        }
        self.queue_script_event(IncomingEvent::ShotThroughWall {
            shooter,
            arguments: shot.arguments(),
        });
    }

    fn queue_script_event(&mut self, event: IncomingEvent) {
        if self.script_events.is_none() {
            return;
        }
        if self.deferred_script_events.len() >= MAX_DEFERRED_SCRIPT_EVENTS {
            self.flush_script_events();
        }
        if self.deferred_script_events.len() < MAX_DEFERRED_SCRIPT_EVENTS {
            self.deferred_script_events.push_back(event);
            self.flush_script_events();
            return;
        }
        if self.script_event_overflow == 0 {
            crate::console::error!(
                "Scripts are not keeping up with player events. Dropping new events until the queue drains."
            );
        }
        self.script_event_overflow += 1;
    }

    pub(super) fn flush_script_events(&mut self) {
        let Some(events) = &self.script_events else {
            self.deferred_script_events.clear();
            return;
        };
        while !self.deferred_script_events.is_empty() {
            match events.incoming.try_reserve() {
                Ok(permit) => permit.send(
                    self.deferred_script_events
                        .pop_front()
                        .expect("deferred script event"),
                ),
                Err(TrySendError::Full(())) => return,
                Err(TrySendError::Closed(())) => self.deferred_script_events.clear(),
            }
        }
        let dropped = std::mem::take(&mut self.script_event_overflow);
        if dropped != 0 {
            crate::console::error!("Dropped {dropped} player events while scripts were busy.");
        }
    }

    fn relay_game_event(&mut self, event: GameEventRelay) {
        let Some(source) = event.source.id() else {
            return;
        };
        for (snapshot, hit) in &event.hits {
            if let Some(target) = snapshot.id()
                && let Some(&peer) = self.player_peers.get(&target)
            {
                let packet =
                    client_event(b"rust_client:damage\0", &rmp_serde::to_vec(hit).unwrap());
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
            }
        }
        if let Some(onesync) = &mut self.onesync {
            for (snapshot, vehicle) in &event.takeovers {
                if let Some(owner) = snapshot.id() {
                    onesync.take_over(source, owner, *vehicle);
                }
            }
        }
        if event.targets.is_empty() {
            return;
        }
        let packet = message(GAME_EVENT_MESSAGE, &[&source.to_le_bytes(), &event.event]);
        for snapshot in &event.targets {
            if let Some(target) = snapshot.id()
                && let Some(&peer) = self.player_peers.get(&target)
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
}

#[cfg(test)]
#[path = "script_event_queue.rs"]
mod script_event_queue;

fn queue_for(
    state: &mut super::GamePeer,
    name: &[u8],
    id: u64,
    bytes: Arc<[u8]>,
    bps: i32,
    now: Instant,
) {
    if state.latent.enqueue(id, bytes, bps, now).is_err() {
        let player = state.player.as_ref().map_or(0, |player| player.id);
        crate::console::error!(
            "Latent event {} for player {player} was dropped, too much is waiting to be sent. Send fewer or smaller latent events at once.",
            String::from_utf8_lossy(name)
        );
    }
}

#[cfg(test)]
#[path = "latent_routing.rs"]
mod latent_routing;
