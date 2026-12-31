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
        self.set_host(peer, net_base);
    }

    pub(super) fn vote_for_host(&mut self, body: &[u8]) {
        let Some((candidate, net_base)) = body
            .split_first_chunk()
            .and_then(|(id, base)| Some((u32::from_le_bytes(*id), base.try_into().ok()?)))
        else {
            return;
        };
        let current = self.host_player.as_ref().map(|host| host.net_id);
        let Some((id, &peer)) = u16::try_from(candidate)
            .ok()
            .filter(|&id| current != Some(id))
            .and_then(|id| Some((id, self.player_peers.get(&id)?)))
        else {
            return;
        };
        let voters = self.peers.values().filter(|state| state.routed).count();
        let votes = self.host_votes.entry(id).or_insert(1);
        *votes += 1;
        if *votes >= (voters * 3).div_ceil(5).max(1) {
            self.host_votes.clear();
            self.set_host(peer, u32::from_le_bytes(net_base));
        }
    }

    fn set_host(&mut self, peer: PeerID, net_base: u32) {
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
