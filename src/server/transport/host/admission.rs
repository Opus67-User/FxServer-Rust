use std::time::Instant;

use rusty_enet::{Packet, PeerID};
use tokio::sync::mpsc;

use crate::{
    config::StartupState,
    server::{
        onesync::{OneSync, control},
        script_events::{IncomingEvent, PlayerDrop},
        sessions::{ConnectedPlayer, PlayerSnapshot, PlayerUpdate},
    },
};

use super::{GameHost, HostPlayer, Player, WaitingConnection, drop_reason, peer_statistics};
use crate::server::transport::{
    packets::{
        GAME_CHANNEL, HANDSHAKE, client_event, connect_fields, convar_packet, host_change,
        player_slot_event, slot_event, token_hash,
    },
    socket::{EndpointPeer, OOB_PREFIX},
};

const SERVER_DROP_RESOURCE: &str = "__cfx_internal:server";

impl GameHost {
    pub(super) fn queue_connect(&mut self, peer: PeerID, body: &[u8]) {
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

    pub(super) fn release_waiters(&mut self) {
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
        self.player_peers.insert(id, peer);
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
        let strict_lockdown = self
            .onesync
            .as_ref()
            .is_some_and(|onesync| onesync.strict_players().contains(&id));
        self.send_frame(peer, strict_lockdown);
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

    pub(super) fn reject(&mut self, peer: PeerID, reason: &str) {
        self.reject_with_reason(peer, reason, drop_reason::SERVER);
    }

    pub(super) fn reject_with_reason(&mut self, peer: PeerID, reason: &str, code: u32) {
        self.send_error(peer, reason.as_bytes());
        self.host.peer_mut(peer).disconnect_now(0);
        self.remove(peer, reason, SERVER_DROP_RESOURCE, code);
    }

    pub(super) fn timeout_reason(&self, peer: PeerID) -> String {
        let elapsed = self
            .peers
            .get(&peer)
            .map_or(0, |state| state.last_packet.elapsed().as_millis());
        format!("Server->client connection timed out. Last seen {elapsed} msec ago.")
    }

    pub(super) fn connection_lost(&mut self, peer: PeerID) {
        let reason = self.timeout_reason(peer);
        self.remove(
            peer,
            &reason,
            SERVER_DROP_RESOURCE,
            drop_reason::CONNECTION_TIMED_OUT,
        );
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

    pub(super) fn update_player_administration(&mut self) {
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
                    if let Some(peer) = self.session_peer(&player) {
                        self.send_error(peer, &reason);
                        self.disconnect(peer);
                    }
                    self.sessions.release_dropped_slot(slot_index);
                }
                PlayerUpdate::Replaced(player) => {
                    if let Some(peer) = self.session_peer(&player) {
                        self.reject_with_reason(peer, "Reconnecting", drop_reason::CLIENT_REPLACED);
                    }
                }
            }
        }
        self.host.flush();
    }

    fn session_peer(&self, player: &PlayerSnapshot) -> Option<PeerID> {
        self.peers.iter().find_map(|(&peer, state)| {
            state
                .player
                .as_ref()
                .is_some_and(|current| current.identity.same_session(player))
                .then_some(peer)
        })
    }

    pub(super) async fn shutdown(&mut self, reason: &str) {
        let reason = format!("Server shutting down: {reason}");
        let peers: Vec<_> = self.peers.keys().copied().collect();
        for peer in peers {
            self.reject_with_reason(peer, &reason, drop_reason::SERVER_SHUTDOWN);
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

    pub(super) fn disconnect(&mut self, peer: PeerID) {
        self.host.peer_mut(peer).disconnect_now(0);
        self.remove(peer, "Dropped.", SERVER_DROP_RESOURCE, drop_reason::SERVER);
    }

    pub(super) fn remove(&mut self, peer: PeerID, reason: &str, resource: &'static str, code: u32) {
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
        if self.player_peers.get(&player.id) == Some(&peer) {
            self.player_peers.remove(&player.id);
        }
        if self.script_events.is_some()
            && let Some(snapshot) = self.sessions.begin_transport_drop(player.id, state.address)
        {
            let ped = self.onesync.as_ref().and_then(|sync| {
                sync.keep_dropped_player(player.id);
                sync.snapshot_player_ped(player.id)
            });
            self.pending_drops.push_back(PlayerDrop::new(
                self.sessions.clone(),
                snapshot,
                ped,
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

    pub(super) fn flush_player_drops(&mut self) {
        let Some(events) = &self.script_events else {
            self.pending_drops.clear();
            return;
        };
        while !self.pending_drops.is_empty() && self.deferred_script_events.is_empty() {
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

fn connect_ok(id: u16, host: Option<&HostPlayer>) -> Packet {
    let (host_id, host_base) = host
        .map(|host| (i32::from(host.net_id), host.net_base as i32))
        .unwrap_or((-1, -1));
    let mut response = HANDSHAKE.to_le_bytes().to_vec();
    response.extend_from_slice(format!(" {id} {host_id} {host_base} -1 -1").as_bytes());
    Packet::reliable(response)
}

fn player_event(event: &[u8], player: &Player) -> Packet {
    player_slot_event(
        event,
        player.id,
        &player.name,
        player.slot.map_or(u32::MAX, u32::from),
    )
}

#[cfg(test)]
#[path = "admission_burst.rs"]
mod admission_burst;
