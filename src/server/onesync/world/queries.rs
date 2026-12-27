use std::collections::BTreeSet;

use crate::{config::StartupState, server::onesync::codec::WireFormat};

use super::{CloneState, Entity, ScriptWorld, VehicleSeat};

impl ScriptWorld {
    pub(crate) fn entity_coordinates(&self, handle: i32) -> Option<[f32; 3]> {
        let world = self.read();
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
        let world = self.read();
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

    pub(crate) fn colshape_samples(&self) -> Vec<(i32, u8, [f32; 3])> {
        let world = self.read();
        world
            .entities
            .values()
            .filter(|entity| entity.state == CloneState::Visible && entity.coordinates.has_position)
            .map(|entity| (entity.handle, entity.net_type, world.own_position(entity)))
            .collect()
    }

    pub(crate) fn entity_marked_as_no_longer_needed(&self, handle: i32) -> Option<bool> {
        let world = self.read();
        if world.pending_removed_handles.contains(&handle) {
            return Some(true);
        }
        let entity = world
            .script_entity(handle)
            .or_else(|| world.entities.get(world.handles.get(&handle)?))?;
        Some(entity.state == CloneState::Removed || entity.population == 5)
    }

    pub(crate) fn entity_exists(&self, handle: i32) -> bool {
        let world = self.read();
        world.live_entity(handle).is_some()
            || world
                .departing
                .as_ref()
                .is_some_and(|ped| ped.handle == handle)
    }

    pub(crate) fn entity_for_handle(&self, handle: i32) -> Option<Entity> {
        self.read().rpc_entity(handle)
    }

    pub(crate) fn script_entity(&self, handle: i32) -> Option<Entity> {
        self.read().script_entity(handle).copied()
    }

    pub(in crate::server::onesync) fn wire_format(&self) -> WireFormat {
        match &self.0.config {
            Some(config) if StartupState::read(config).game_name() == "rdr3" => WireFormat::Rdr3,
            _ => WireFormat::Standard,
        }
    }

    pub(crate) fn mount(&self, ped: Entity) -> Option<i32> {
        self.entity_for_object(ped.mount?.horse)
            .map(|horse| horse.handle)
    }

    pub(crate) fn ped_vehicle(&self, ped: Entity, last: bool) -> Option<i32> {
        let id = if last {
            ped.last_vehicle?
        } else {
            ped.coordinates.seat?.vehicle
        };
        let vehicle = self.entity_for_object(id)?;
        (vehicle.kind == 2).then_some(vehicle.handle)
    }

    pub(crate) fn seat_ped(&self, vehicle: Entity, seat: u8, last: bool) -> Option<i32> {
        let world = self.read();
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
        self.read()
            .entity(object_id)
            .filter(|entity| entity.state != CloneState::Removed)
    }

    pub(crate) fn entity_pool(&self, kind: u8) -> Vec<i32> {
        let mut entries: Vec<_> = self
            .read()
            .entities
            .values()
            .filter(|entity| entity.kind == kind && entity.state != CloneState::Removed)
            .map(|entity| (entity.creation, entity.handle))
            .collect();
        entries.sort_unstable();
        entries.into_iter().map(|(_, handle)| handle).collect()
    }
}
