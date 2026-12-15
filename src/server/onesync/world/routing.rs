use super::{CloneState, EntityLockdown, ScriptWorld};

impl ScriptWorld {
    pub(crate) fn set_player_bucket(&self, player: u16, bucket: i32) -> Option<i32> {
        let mut world = self.read();
        let state = world.players.get_mut(&player)?;
        let before = std::mem::replace(&mut state.bucket, bucket);
        if let Some(id) = state.ped
            && let Some(entity) = world.entities.get_mut(&id)
        {
            entity.bucket = bucket;
        }
        Some(before)
    }

    pub(crate) fn set_player_culling_radius(&self, player: u16, radius: f32) -> bool {
        let mut world = self.read();
        let Some(state) = world.players.get_mut(&player) else {
            return false;
        };
        if radius >= 0.0 {
            state.culling_radius_squared = radius * radius;
        }
        true
    }

    pub(crate) fn set_entity_culling_radius(&self, handle: i32, radius: f32) {
        let mut world = self.read();
        if let Some(&id) = world.handles.get(&handle)
            && let Some(entity) = world.entities.get_mut(&id)
            && entity.state != CloneState::Removed
        {
            entity.culling_radius_squared = radius * radius;
            world.radius_revision = world.radius_revision.wrapping_add(1);
        }
    }

    pub(crate) fn set_entity_bucket(&self, handle: i32, bucket: i32) -> Option<i32> {
        let mut world = self.read();
        let object_id = *world.handles.get(&handle)?;
        let entity = world.entities.get_mut(&object_id)?;
        if entity.state == CloneState::Removed {
            return None;
        }
        let before = std::mem::replace(&mut entity.bucket, bucket);
        Some(before)
    }

    pub(crate) fn set_population(&self, bucket: i32, enabled: bool) {
        let mut world = self.read();
        if enabled {
            world.disabled_population.remove(&bucket);
        } else {
            world.disabled_population.insert(bucket);
        }
    }

    pub(crate) fn set_lockdown(&self, bucket: i32, mode: &[u8]) {
        if let Some(mode) = EntityLockdown::from_bucket_mode(mode) {
            self.read().lockdown.insert(bucket, mode);
        }
    }
}
