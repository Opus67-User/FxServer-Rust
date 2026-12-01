mod codec;
pub(super) mod control;
mod events;
pub(super) mod pistol;
mod population;
mod replication;

use std::path::Path;

use anyhow::Result;

use self::{codec::Dictionary, control::ObjectIds, replication::Replication};

pub(super) use events::MESSAGE as GAME_EVENT_MESSAGE;

pub(super) struct OneSync {
    dictionary: Dictionary,
    objects: ObjectIds,
    replication: Replication,
    population: Option<population::Population>,
}

impl OneSync {
    pub(super) fn new(dictionary_path: &Path, population_enabled: bool) -> Result<Self> {
        let mut replication = Replication::default();
        replication.set_trace(
            std::env::var("FXSERVER_RUST_LOG_TRANSPORT").is_ok_and(|value| value == "1"),
        );
        Ok(Self {
            dictionary: Dictionary::load(dictionary_path)?,
            objects: ObjectIds::default(),
            replication,
            population: population_enabled.then(population::Population::default),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self {
            dictionary: Dictionary::for_test(),
            objects: ObjectIds::default(),
            replication: Replication::default(),
            population: None,
        }
    }

    pub(super) fn add_peer(&mut self, player: u16) {
        self.replication.add_peer(player);
    }

    pub(super) fn remove_peer(&mut self, player: u16) {
        self.replication.remove_peer(player);
        self.objects.remove_player(player);
        if let Some(population) = &mut self.population {
            population.remove(player);
        }
    }

    pub(super) fn population_updates(&mut self, now: u64) -> Vec<(u16, Vec<u8>)> {
        self.population
            .as_mut()
            .map_or_else(Vec::new, |population| {
                population.update(now, self.replication.player_positions())
            })
    }

    pub(super) fn grant(&mut self, player: u16, count: usize) -> Vec<u8> {
        self.objects.grant(player, count)
    }

    pub(super) fn route(&mut self, player: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let packet = codec::decode_client(payload, false, &self.dictionary)?;
        let batch = self
            .replication
            .handle(player, packet, |id| self.objects.owns(player, id))?;
        for (object, owner) in batch.transfers {
            self.objects.transfer(object, player, owner);
        }
        codec::encode_acks(batch.frame, &batch.acks, false)
    }

    pub(super) fn game_event<'a>(
        &self,
        sender: u16,
        target: u16,
        body: &'a [u8],
    ) -> Option<(&'a [u8], &'static str)> {
        let event = events::GameEvent::read(body)?;
        (sender != target
            && event.targets(target)
            && event
                .vehicle
                .is_none_or(|id| self.replication.can_request_control(sender, target, id)))
        .then(|| (event.event(), event.name))
    }

    pub(super) fn pistol_impact(&self, player: u16, body: &[u8]) -> Option<[f32; 3]> {
        let (_, position) = self
            .replication
            .player_positions()
            .find(|&(id, _)| id == player)?;
        pistol::impact(body, position)
    }

    pub(super) fn nack(&mut self, player: u16, packet: &[u8]) {
        self.replication.handle_nak(player, packet);
    }

    pub(super) fn frame(&mut self, player: u16, now_millis: u64) -> Option<Vec<u8>> {
        self.replication.frame(player, now_millis)
    }
}
