use rusty_enet::{Packet, PeerID};

use super::{GameHost, HostPlayer};
use crate::server::transport::packets::{DATA_CHANNEL, host_change, packet_type, read_route};

impl GameHost {
    pub(super) fn route(&mut self, source: u16, body: &[u8]) -> Option<(u16, usize)> {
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

    pub(super) fn elect_host(&mut self, peer: PeerID, body: &[u8]) {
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
}

#[cfg(test)]
mod tests;
