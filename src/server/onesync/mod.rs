mod codec;
pub(super) mod control;
mod events;
pub(super) mod pistol;
mod population;
mod replication;
pub(super) mod state_bags;
mod world;

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use anyhow::Result;

use self::{codec::Dictionary, control::ObjectIds, replication::Replication};

pub(super) use events::MESSAGE as GAME_EVENT_MESSAGE;
pub(crate) use world::{Entity as ScriptEntity, OrphanMode, ScriptWorld, SpawnKind, WorldEvent};

pub(super) struct OneSync {
    dictionary: Dictionary,
    objects: Arc<Mutex<ObjectIds>>,
    replication: Replication,
    population: Option<population::Population>,
    player_capacity: u16,
}

impl OneSync {
    pub(super) fn new(
        dictionary_path: &Path,
        population_enabled: bool,
        player_capacity: u16,
    ) -> Result<Self> {
        let mut replication = Replication::default();
        replication.set_trace(
            std::env::var("FXSERVER_RUST_LOG_TRANSPORT").is_ok_and(|value| value == "1"),
        );
        Ok(Self {
            dictionary: Dictionary::load(dictionary_path)?,
            objects: Arc::default(),
            replication,
            population: population_enabled.then(population::Population::default),
            player_capacity,
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(player_capacity: u16) -> Self {
        Self {
            dictionary: Dictionary::for_test(),
            objects: Arc::default(),
            replication: Replication::default(),
            population: None,
            player_capacity,
        }
    }

    pub(super) fn set_script_world(&mut self, world: ScriptWorld) {
        self.objects = world.object_ids();
        self.replication.set_script_world(world);
    }

    pub(super) fn process_world(&mut self, now: u64) {
        self.replication.process_world(now);
    }

    pub(super) fn peers_share_bucket(&self, sender: u16, target: u16) -> bool {
        self.replication.peers_share_bucket(sender, target)
    }

    pub(super) fn add_peer(&mut self, player: u16) {
        self.replication.add_peer(player);
    }

    pub(super) fn remove_peer(&mut self, player: u16) {
        let transfers = self.replication.remove_peer(player);
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        for (vehicle, owner) in transfers {
            objects.transfer(vehicle, player, owner);
        }
        objects.remove_player(player);
        drop(objects);
        if let Some(population) = &mut self.population {
            population.remove(player);
        }
    }

    pub(super) fn population_updates(&mut self, now: u64) -> Vec<(u16, Vec<u8>)> {
        self.population
            .as_mut()
            .map_or_else(Vec::new, |population| {
                population.update(now, self.replication.population_positions())
            })
    }

    pub(super) fn grant(&mut self, player: u16, count: usize) -> Vec<u8> {
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        let count = count.min(objects.remaining_share(player, self.player_capacity));
        objects.grant(player, count, |id| self.replication.id_is_pending(id))
    }

    pub(super) fn route(&mut self, player: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let packet = codec::decode_client(payload, false, &self.dictionary)?;
        let batch = self.replication.handle(player, packet, |id| {
            self.objects
                .lock()
                .expect("OneSync object ID lock")
                .owns(player, id)
        })?;
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        for (object, owner) in batch.transfers {
            objects.transfer(object, player, owner);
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
            && self.peers_share_bucket(sender, target)
            && event.targets(target)
            && event
                .vehicle
                .is_none_or(|id| self.replication.can_request_control(sender, target, id)))
        .then(|| (event.event(), event.name))
    }

    pub(super) fn pistol_impact(&self, player: u16, body: &[u8]) -> Option<[f32; 3]> {
        let position = self.replication.player_position(player)?;
        pistol::impact(body, position)
    }

    pub(super) fn reap_state_bags<'a>(
        &self,
        recipients: impl Iterator<Item = &'a state_bags::SentBags>,
    ) {
        self.replication.reap_state_bags(recipients);
    }

    pub(super) fn state_bag_updates(
        &self,
        player: u16,
        sent: &mut state_bags::SentBags,
    ) -> Vec<state_bags::BagUpdate> {
        self.replication.state_bag_updates(player, sent)
    }

    pub(super) fn nack(&mut self, player: u16, packet: &[u8]) {
        self.replication.handle_nak(player, packet);
    }

    pub(super) fn frame(&mut self, player: u16, now_millis: u64) -> Option<Vec<Vec<u8>>> {
        self.replication.frame(player, now_millis)
    }
}
