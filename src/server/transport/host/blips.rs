use rusty_enet::{Packet, PeerID};

use super::GameHost;
use crate::server::{
    onesync::RpcTarget,
    script_events::{BlipOperation, BlipRpc, MAX_BLIP_ENTRIES},
    transport::packets::{GAME_CHANNEL, client_event, message},
};

#[derive(Clone)]
pub(super) struct BlipPackets {
    native: Packet,
    managed: Option<Packet>,
}

fn command<T: serde::Serialize>(token: u32, op: &str, value: T) -> Packet {
    client_event(
        b"rust_blips:apply\0",
        &rmp_serde::to_vec(&(token, op, value)).expect("serializable blip update"),
    )
}

impl BlipPackets {
    fn select(&self, managed: bool) -> Option<&Packet> {
        if managed {
            self.managed.as_ref()
        } else {
            Some(&self.native)
        }
    }
}

impl GameHost {
    pub(super) fn replay_blips(&mut self, peer: PeerID) {
        let Some(state) = self.peers.get(&peer) else {
            return;
        };
        for replay in self.blip_replays.values() {
            for packets in replay.creation.iter().chain(&replay.sprite) {
                if let Some(packet) = packets.select(state.managed_blips) {
                    let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, packet);
                }
            }
        }
    }

    pub(super) fn send_blip(&mut self, rpc: BlipRpc) {
        let token = rpc.token;
        let native = message("msgRpcNative", &[&rpc.encode()]);
        let floats = |word: i32| f32::from_bits(word as u32);
        let managed = match rpc.operation {
            BlipOperation::Coordinate(a) => Some(command(token, "coord", a.map(floats))),
            BlipOperation::Radius(a) => Some(command(token, "radius", a.map(floats))),
            BlipOperation::Area(a) => Some(command(token, "area", a.map(floats))),
            BlipOperation::Entity { context, handle } if context > u16::MAX as u32 => {
                self.pending_blips.insert(token, handle);
                None
            }
            BlipOperation::Entity { context, .. } => Some(command(token, "entity", context)),
            BlipOperation::Sprite(sprite) => Some(command(token, "sprite", sprite)),
            BlipOperation::Remove => Some(command(token, "remove", ())),
        };
        let packets = BlipPackets { native, managed };
        match rpc.operation {
            BlipOperation::Sprite(_) => {
                if self.blip_replays.len() < MAX_BLIP_ENTRIES
                    || (1..=MAX_BLIP_ENTRIES as u32).contains(&token)
                    || self.blip_replays.contains_key(&token)
                {
                    self.blip_replays.entry(token).or_default().sprite = Some(packets.clone());
                }
            }
            BlipOperation::Remove => {
                self.pending_blips.remove(&token);
                self.blip_replays.remove(&token);
            }
            _ => self.blip_replays.entry(token).or_default().creation = Some(packets.clone()),
        }
        for (&peer, state) in &self.peers {
            if state.player.is_some()
                && let Some(packet) = packets.select(state.managed_blips)
            {
                let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, packet);
            }
        }
        self.host.flush();
    }

    pub(super) fn resolve_pending_blips(&mut self) {
        let Some(sync) = &self.onesync else { return };
        self.pending_blips.retain(|&token, handle| {
            let Some(target) = sync.rpc_target(*handle) else {
                return false;
            };
            let RpcTarget::Peer { context, .. } = target else {
                return true;
            };
            let Ok(id) = u16::try_from(context) else {
                return true;
            };
            let Some(replay) = self.blip_replays.get_mut(&token) else {
                return false;
            };
            let Some(creation) = replay.creation.as_mut() else {
                return false;
            };
            creation.managed = Some(command(token, "entity", id));
            for (&peer, state) in &self.peers {
                if state.managed_blips {
                    for packet in creation
                        .managed
                        .iter()
                        .chain(replay.sprite.iter().filter_map(|s| s.managed.as_ref()))
                    {
                        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, packet);
                    }
                }
            }
            false
        });
    }
}
