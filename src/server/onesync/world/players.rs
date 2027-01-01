use super::{
    Arc, BagId, CameraFocus, DroppedPlayer, Entity, Player, PlayerModifiers, PlayerProtection,
    PlayerWanted, ScriptWorld,
};

impl ScriptWorld {
    pub(crate) fn refresh_fog_bypass(&self, observer: Option<u16>, allowed: impl Fn(u16) -> bool) {
        let observers = {
            let world = self.shared();
            match observer {
                Some(id) => {
                    let Some(player) = world.players.get(&id) else {
                        return;
                    };
                    vec![(id, player.generation)]
                }
                None => world
                    .players
                    .iter()
                    .map(|(&id, player)| (id, player.generation))
                    .collect(),
            }
        };
        for (id, generation) in observers {
            let bypass = allowed(id);
            if let Some(player) = self.read().players.get_mut(&id)
                && player.generation == generation
            {
                player.bypass_fow = bypass;
            }
        }
    }

    pub(crate) fn set_player_visibility(&self, id: u16, visible: bool, bypass_fow: bool) {
        let mut world = self.read();
        let Some(player) = world.players.get_mut(&id) else {
            return;
        };
        player.script_bypass_fow = bypass_fow;
        if visible {
            world.hidden_players.remove(&id);
        } else {
            world.hidden_players.insert(id);
        }
    }

    pub(in crate::server::onesync) fn add_player(&self, id: u16) {
        let mut world = self.read();
        let generation = world.next_player_generation;
        let initial_bag_revision = world.bags.revision();
        if let std::collections::btree_map::Entry::Vacant(entry) = world.players.entry(id) {
            entry.insert(Player {
                generation,
                initial_bag_revision,
                ..Player::default()
            });
            world.next_player_generation += 1;
        }
        world.dropped_players.remove(&id);
    }

    pub(in crate::server::onesync) fn keep_dropped_player(&self, id: u16) {
        let mut world = self.read();
        let Some(bucket) = world.player_bucket(id) else {
            return;
        };
        let bags = world.bags.detach(BagId::Player(id));
        world.bags.release(&bags);
        world
            .dropped_players
            .insert(id, DroppedPlayer { bucket, bags });
    }

    pub(crate) fn forget_dropped_player(&self, id: u16) {
        self.read().dropped_players.remove(&id);
    }

    pub(in crate::server::onesync) fn remove_player(&self, id: u16) {
        let mut world = self.read();
        world.players.remove(&id);
        world.hidden_players.remove(&id);
        for entity in world.entities.values_mut() {
            if entity.first_owner == Some(id) {
                entity.first_owner = None;
            }
        }
        world.bags.remove(BagId::Player(id));
        world
            .pending_creations
            .retain(|_, pending| pending.owner != Some(id));
    }

    pub(in crate::server::onesync) fn snapshot_player_ped(&self, id: u16) -> Option<Arc<Entity>> {
        let world = self.shared();
        let player = world.players.get(&id)?;
        let Some(object) = player.ped else {
            return player.last_ped.clone();
        };
        Some(Arc::new(world.freeze_ped(*world.entity(object)?)))
    }

    pub(crate) fn last_removed_player_ped(&self, id: u16) -> Option<Arc<Entity>> {
        self.shared().players.get(&id)?.last_ped.clone()
    }

    pub(crate) fn with_departing_player<T>(
        &self,
        ped: Arc<Entity>,
        dispatch: impl FnOnce() -> T,
    ) -> T {
        let previous = self.read().departing.replace(ped);
        let result = dispatch();
        self.read().departing = previous;
        result
    }

    pub(crate) fn player_ped(&self, player: u16) -> Option<i32> {
        Some(self.shared().player_entity(player)?.handle)
    }

    pub(crate) fn player_protection(&self, player: u16) -> Option<PlayerProtection> {
        let world = self.shared();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.protection)
    }

    pub(in crate::server::onesync) fn player_weapon(&self, player: u16) -> Option<u32> {
        let world = self.shared();
        Some(world.player_entity(player)?.flags.current_weapon)
    }

    pub(crate) fn player_modifiers(&self, player: u16) -> Option<PlayerModifiers> {
        let world = self.shared();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.modifiers)
    }

    pub(crate) fn player_uses_free_camera(&self, player: u16) -> bool {
        let world = self.shared();
        world
            .players
            .get(&player)
            .and_then(|player| world.entity(player.ped?))
            .is_some_and(|entity| !matches!(entity.player_sync.camera.focus, CameraFocus::Player))
    }

    pub(crate) fn player_camera_rotation(&self, player: u16) -> Option<[f32; 3]> {
        let world = self.shared();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.camera.rotation)
    }

    pub(crate) fn player_voice_proximity_override(&self, player: u16) -> Option<[f32; 3]> {
        let world = self.shared();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.voice)
    }

    pub(crate) fn player_focus_position(&self, player: u16) -> Option<[f32; 3]> {
        self.shared().player_focus_position(player)
    }

    pub(crate) fn player_bucket(&self, player: u16) -> Option<i32> {
        let world = self.shared();
        world
            .dropped_players
            .get(&player)
            .map(|dropped| dropped.bucket)
            .or_else(|| world.player_bucket(player))
    }

    pub(crate) fn player_wanted(&self, player: u16) -> Option<PlayerWanted> {
        let world = self.shared();
        let ped = world.players.get(&player)?.ped?;
        Some(world.entity(ped)?.flags.wanted)
    }
}
