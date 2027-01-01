use std::{
    collections::BTreeSet,
    sync::{MutexGuard, PoisonError},
};

use super::{CloneState, Entity, MapAnswers, ScriptWorld, VehicleSeat};

impl ScriptWorld {
    pub(crate) fn entity_coordinates(&self, handle: i32) -> Option<[f32; 3]> {
        let world = self.shared();
        let entity = world.script_entity(handle)?;
        Some(world.entity_position(entity))
    }

    pub(crate) fn entities_in_radius(
        &self,
        origin: [f32; 3],
        radius: f32,
        kind: i32,
        sort_by_distance: bool,
        models: &BTreeSet<i32>,
    ) -> Vec<i32> {
        if !(1..=3).contains(&kind) {
            return Vec::new();
        }
        let world = self.shared();
        let limit = radius * radius;
        let [ox, oy, oz] = origin;
        let mut matches = Vec::with_capacity(world.entities.len().min(128));
        for entity in world.entities.values() {
            if i32::from(entity.kind) != kind
                || entity.state == CloneState::Removed
                || (!models.is_empty() && !models.contains(&(entity.model as i32)))
            {
                continue;
            }
            let [x, y, z] = world.entity_position(entity);
            let [dx, dy, dz] = [x - ox, y - oy, z - oz];
            let distance = dx * dx + dy * dy + dz * dz;
            if distance >= limit {
                continue;
            }
            matches.push((entity.creation, entity.handle, distance));
        }
        drop(world);
        if sort_by_distance {
            matches.sort_unstable_by(|left, right| {
                left.2
                    .total_cmp(&right.2)
                    .then_with(|| left.0.cmp(&right.0))
            });
        } else {
            matches.sort_unstable_by_key(|&(creation, _, _)| creation);
        }
        matches.into_iter().map(|(_, handle, _)| handle).collect()
    }

    pub(crate) fn players_in_radius(&self, [ox, oy, oz]: [f32; 3], radius: f32) -> Vec<u16> {
        let world = self.shared();
        let limit = radius * radius;
        let mut matches: Vec<_> = world
            .players
            .keys()
            .filter_map(|&id| {
                let ped = world.player_entity(id)?;
                let [x, y, z] = world.entity_position(ped);
                let [dx, dy, dz] = [x - ox, y - oy, z - oz];
                let distance = dx * dx + dy * dy + dz * dz;
                (ped.state != CloneState::Removed && distance < limit).then_some((distance, id))
            })
            .collect();
        drop(world);
        matches.sort_unstable_by(|left, right| {
            left.0
                .total_cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        matches.into_iter().map(|(_, id)| id).collect()
    }

    pub(crate) fn players_in_bucket(&self, bucket: i32) -> Vec<u16> {
        let world = self.shared();
        let players = world.players.iter();
        players
            .filter(|(_, player)| player.bucket == bucket)
            .map(|(&id, _)| id)
            .collect()
    }

    fn map(&self) -> MutexGuard<'_, Option<Box<dyn MapAnswers>>> {
        self.0.map.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::server::onesync) fn set_map(&self, map: Option<Box<dyn MapAnswers>>) {
        *self.map() = map;
    }

    pub(crate) fn line_of_sight(&self, from: [f32; 3], to: [f32; 3]) -> Option<bool> {
        let map = self.map();
        let valid = from.iter().chain(&to).all(|axis| axis.is_finite());
        Some(valid && map.as_ref()?.line_of_sight(from, to))
    }

    pub(crate) fn ground(&self, point: [f32; 3]) -> Option<Option<f32>> {
        let map = self.map();
        let map = map.as_ref()?;
        let valid = point.iter().all(|axis| axis.is_finite());
        Some(valid.then(|| map.ground(point)).flatten())
    }

    pub(crate) fn colshape_samples(&self) -> Vec<(i32, u8, [f32; 3])> {
        self.shared()
            .entities
            .values()
            .filter(|entity| entity.state == CloneState::Visible && entity.coordinates.has_position)
            .map(|entity| (entity.handle, entity.wire_type, entity.coordinates.position))
            .collect()
    }

    pub(crate) fn entity_marked_as_no_longer_needed(&self, handle: i32) -> Option<bool> {
        let world = self.shared();
        if world.pending_removed_handles.contains(&handle) {
            return Some(true);
        }
        let entity = world
            .script_entity(handle)
            .or_else(|| world.entities.get(world.handles.get(&handle)?))?;
        Some(entity.state == CloneState::Removed || entity.population == 5)
    }

    pub(crate) fn entity_exists(&self, handle: i32) -> bool {
        let world = self.shared();
        world.live_entity(handle).is_some()
            || world
                .departing
                .as_ref()
                .is_some_and(|ped| ped.handle == handle)
    }

    pub(crate) fn entity_for_handle(&self, handle: i32) -> Option<Entity> {
        self.shared().rpc_entity(handle)
    }

    pub(crate) fn script_entity(&self, handle: i32) -> Option<Entity> {
        self.shared().script_entity(handle).copied()
    }

    pub(crate) fn ped_vehicle(&self, ped: Entity, last: bool) -> Option<i32> {
        let id = if last {
            ped.last_vehicle?
        } else {
            ped.coordinates.seat?.vehicle
        };
        let world = self.shared();
        let vehicle = world.entity(id)?;
        (vehicle.kind == 2 && vehicle.state != CloneState::Removed).then_some(vehicle.handle)
    }

    pub(crate) fn mount(&self, ped: Entity) -> Option<i32> {
        let world = self.shared();
        let mount = world.entity(ped.mount?.vehicle)?;
        (mount.state != CloneState::Removed).then_some(mount.handle)
    }

    pub(crate) fn seat_ped(&self, vehicle: Entity, seat: u8, last: bool) -> Option<i32> {
        let world = self.shared();
        let occupants = world.vehicle_seats.get(&VehicleSeat {
            vehicle: vehicle.object_id,
            index: seat,
        })?;
        let ped_handle = if last {
            occupants.last
        } else {
            occupants.current
        }?;
        let ped = world.entities.get(world.handles.get(&ped_handle)?)?;
        (ped.kind == 1 && ped.state != CloneState::Removed).then_some(ped.handle)
    }

    pub(crate) fn entity_for_object(&self, object_id: u16) -> Option<Entity> {
        self.shared()
            .entity(object_id)
            .filter(|entity| entity.state != CloneState::Removed)
            .copied()
    }

    pub(crate) fn entity_pool(&self, kind: u8) -> Vec<i32> {
        let mut entries: Vec<_> = self
            .shared()
            .entities
            .values()
            .filter(|entity| entity.kind == kind && entity.state != CloneState::Removed)
            .map(|entity| (entity.creation, entity.handle))
            .collect();
        entries.sort_unstable();
        entries.into_iter().map(|(_, handle)| handle).collect()
    }
}
