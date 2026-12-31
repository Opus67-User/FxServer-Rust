use std::time::{Duration, Instant};

use rusty_enet::{Packet, PeerID};

use crate::{
    config::StartupState,
    metrics::Metrics,
    server::{
        latent_events::MAX_SEND_PER_TICK,
        onesync::{
            ARRAY_UPDATE_MESSAGE, GAME_EVENT_MESSAGE, OneSync, control,
            state_bags::ingress as state_bag_ingress,
        },
        script_events::game_event_limit,
    },
};

use super::{GameHost, drop_reason, peer_statistics};
use crate::server::transport::{
    ReplicatedConvars,
    packets::{
        DATA_CHANNEL, GAME_CHANNEL, client_event, message, packet_type, read_route, slot_event,
    },
};

pub(super) fn fog_status(enabled: bool) -> Packet {
    client_event(
        b"rust_client:fog\0",
        &rmp_serde::to_vec(&[enabled]).unwrap(),
    )
}

const HOST_WAIT_TIMEOUT: Duration = Duration::from_secs(90);
const FRAME_INTERVAL: Duration = Duration::from_secs(1);

impl GameHost {
    pub(super) fn receive_onesync(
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
            let limit = *self.game_event_limit.get_or_insert_with(|| {
                game_event_limit(
                    self.script_events
                        .as_ref()
                        .map(|events| StartupState::read(&events.state))
                        .as_deref(),
                )
            });
            if self
                .peers
                .get_mut(&peer)
                .is_some_and(|state| state.game_event_budget.consume(limit, 1.0, Instant::now()))
            {
                self.route_game_event(source, body);
            } else {
                self.reject_with_reason(
                    peer,
                    "Reliable netGameEvent overflow.",
                    drop_reason::NET_GAME_EVENT_RATE_LIMIT,
                );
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
                    self.reject_with_reason(
                        peer,
                        "Reliable state bag packet overflow.",
                        drop_reason::STATE_BAG_RATE_LIMIT,
                    );
                }
            }
        }
    }

    pub(super) fn send_object_ids(&mut self, peer: PeerID, player: u16, count: usize) {
        if let Some(onesync) = &mut self.onesync {
            let ids = onesync.grant(player, count);
            let packet = message("msgObjectIds", &[&ids]);
            let _ = self.host.peer_mut(peer).send(DATA_CHANNEL, &packet);
        }
    }

    pub(super) fn send_frame(&mut self, peer: PeerID, strict_lockdown: bool) {
        let style = u8::from(self.onesync.as_ref().is_some_and(OneSync::arq));
        let frame = message("msgFrame", &[&[0; 4], &[u8::from(strict_lockdown), style]]);
        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &frame);
        if let Some(state) = self.peers.get_mut(&peer) {
            state.last_frame = Instant::now();
            state.strict_lockdown = strict_lockdown;
        }
    }

    pub(super) fn update_peers(&mut self, metrics: Option<&Metrics>) {
        let started = Instant::now();
        if let Some(packet) = self.convars.as_mut().and_then(ReplicatedConvars::changes) {
            for (&peer, state) in &self.peers {
                if state.player.is_some() {
                    let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &packet);
                }
            }
        }
        let previous_fog = self.onesync.as_ref().is_some_and(OneSync::fog_enabled);
        let style_changed = self.onesync.as_mut().is_some_and(OneSync::refresh_settings);
        let fog = self.onesync.as_ref().is_some_and(OneSync::fog_enabled);
        let change = (previous_fog != fog).then(|| fog_status(fog));
        let mut expired = Vec::new();
        let mut frames = Vec::new();
        let strict_players = self
            .onesync
            .as_ref()
            .map(OneSync::strict_players)
            .unwrap_or_default();
        for (&peer, state) in &self.peers {
            if state.player.is_some()
                && let Some(packet) = &change
            {
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, packet);
            }
            let waiting_timed_out = state
                .waiting
                .as_ref()
                .is_some_and(|waiting| waiting.started.elapsed() >= HOST_WAIT_TIMEOUT);
            if waiting_timed_out
                || state.last_packet.elapsed() >= crate::server::sessions::PEER_TIMEOUT
            {
                expired.push((peer, waiting_timed_out));
            } else if let Some(player) = &state.player {
                let strict_lockdown = strict_players.contains(&player.id);
                if style_changed
                    || strict_lockdown != state.strict_lockdown
                    || state.last_frame.elapsed() >= FRAME_INTERVAL
                {
                    frames.push((peer, strict_lockdown));
                }
            }
        }
        for (peer, waiting_timed_out) in expired {
            if waiting_timed_out {
                self.reject(peer, "Timed out waiting for the game host.");
            } else {
                let reason = self.timeout_reason(peer);
                self.reject_with_reason(peer, &reason, drop_reason::CONNECTION_TIMED_OUT);
            }
        }
        self.sessions
            .update_player_peer_statistics(self.peers.iter().filter_map(|(&peer, state)| {
                let player = state.player.as_ref()?;
                let statistics = peer_statistics(self.host.peer(peer));
                Some((player.id, state.address, statistics))
            }));
        for (peer, strict_lockdown) in frames {
            self.send_frame(peer, strict_lockdown);
        }
        let enabled = self.latent_events_enabled();
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_latent_tick);
        self.last_latent_tick = now;
        let mut peers: Vec<_> = self
            .peers
            .iter_mut()
            .filter_map(|(&peer, state)| {
                (state.player.is_some() && state.latent.prepare_tick(now, enabled))
                    .then_some((peer, &mut state.latent))
            })
            .collect();
        if !peers.is_empty() {
            let mut budget = MAX_SEND_PER_TICK;
            self.latent_cursor %= peers.len();
            peers.rotate_left(self.latent_cursor);
            for (offset, (peer, latent)) in peers.into_iter().enumerate() {
                let connection = self.host.peer_mut(peer);
                latent.send_due(now, elapsed, &mut budget, |packet| {
                    let _ = connection.send(DATA_CHANNEL, &packet);
                });
                if budget == 0 {
                    self.latent_cursor += offset + 1;
                    break;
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
            if onesync.needs_latency() {
                for (&peer, state) in &self.peers {
                    if let Some(player) = &state.player {
                        let ping = peer_statistics(self.host.peer(peer)).ping();
                        onesync.report_latency(player.id, ping.try_into().unwrap_or(0));
                    }
                }
            }
            onesync.start_random_test(now, &self.sessions);
            let occupied = onesync.process_world(now);
            for (id, grid) in onesync.population_updates(now) {
                if let Some(&peer) = self.player_peers.get(&id) {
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
            let index = onesync.spatial_index();
            let order = replica_schedule(
                &mut self.replica_order,
                self.peers
                    .iter()
                    .filter_map(|(&peer, state)| state.player.as_ref().map(|_| peer)),
                self.next_replica,
            );
            let order: Vec<_> = order.copied().collect();
            let players: Vec<_> = order
                .iter()
                .map(|peer| self.peers[peer].player.as_ref().unwrap().id)
                .collect();
            let deadline = Instant::now() + super::SERVICE_INTERVAL / 3;
            let mut frames = onesync
                .frames_for_tick(&players, now, &occupied, index.as_ref(), deadline)
                .into_iter();
            if let Some(&peer) = order.get(frames.len()) {
                self.next_replica = peer;
            }
            let holders = onesync.bag_holders();
            for peer in order {
                let state = self.peers.get_mut(&peer).unwrap();
                let player = state.player.as_ref().unwrap();
                let connection = self.host.peer_mut(peer);
                let fragments = frames.next().flatten();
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
                for update in
                    onesync.state_bag_updates_from(&holders, player.id, &mut state.sent_bags)
                {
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
        for rpc in std::mem::take(&mut self.deferred_entity_rpcs)
            .into_values()
            .flatten()
        {
            self.send_entity_rpc(rpc);
        }
    }
}

fn replica_schedule(
    cache: &mut Vec<PeerID>,
    members: impl Iterator<Item = PeerID> + Clone,
    next: PeerID,
) -> std::iter::Chain<std::slice::Iter<'_, PeerID>, std::slice::Iter<'_, PeerID>> {
    let count = cache.len() / 2;
    let observed = &cache[..count];
    if !members.clone().eq(observed.iter().copied()) {
        cache.clear();
        cache.extend(members);
        cache.extend_from_within(..);
        let count = cache.len() / 2;
        cache[count..].sort_unstable();
    }
    let sorted = &cache[cache.len() / 2..];
    let (before, after) = sorted.split_at(sorted.partition_point(|&peer| peer < next));
    after.iter().chain(before)
}

#[cfg(test)]
mod replica_order_tests {
    use super::*;

    fn baseline(order: &mut Vec<PeerID>, members: impl Iterator<Item = PeerID>, next: PeerID) {
        order.clear();
        order.extend(members);
        order.sort_unstable();
        let start = order.partition_point(|&peer| peer < next);
        order.rotate_left(start);
    }

    #[test]
    fn fair_rotation_and_reconnects() {
        let mut members: Vec<_> = (0..1000).rev().map(PeerID).collect();
        let mut cache = Vec::new();
        let mut expected = Vec::new();
        let mut visits = [0; 1000];
        let mut next = PeerID(997);
        for _ in 0..125 {
            baseline(&mut expected, members.iter().copied(), next);
            let order = replica_schedule(&mut cache, members.iter().copied(), next);
            assert!(order.eq(&expected));
            for peer in &expected[..8] {
                visits[peer.0] += 1;
            }
            next = expected[8];
        }
        assert_eq!(visits, [1; 1000]);
        for replacement in [1001, 997] {
            members[2] = PeerID(replacement);
            baseline(&mut expected, members.iter().copied(), next);
            assert!(replica_schedule(&mut cache, members.iter().copied(), next).eq(&expected));
        }
        members.reverse();
        for size in [997, 1, 0, 1000] {
            let peers = members[..size].iter().copied();
            baseline(&mut expected, peers.clone(), next);
            assert!(replica_schedule(&mut cache, peers, next).eq(&expected));
        }
    }
}
