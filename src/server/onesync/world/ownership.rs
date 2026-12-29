use std::{collections::BTreeSet, time::Duration};

use super::{
    CloneState, EntityLockdown, OrphanMode, RequestControlFilter, ScriptWorld, VehicleSeat,
    is_vehicle,
};

impl ScriptWorld {
    pub(in crate::server::onesync) fn note_first_owner_drop(&self, owner: u16) {
        let mut world = self.read();
        let mut deleted = Vec::new();
        for entity in world.entities.values_mut() {
            if entity.first_owner == Some(owner) {
                entity.first_owner = None;
                entity.first_owner_dropped = true;
                if entity.orphan_mode == OrphanMode::DeleteOnFirstOwnerDrop {
                    deleted.push(entity.object_id);
                }
            }
        }
        for id in deleted {
            world.mark_removed(id);
        }
    }

    pub(in crate::server::onesync) fn returning_owner(&self, object: u16) -> Option<u16> {
        let world = self.shared();
        let entity = world.entities.get(&object)?;
        (entity.state != CloneState::Removed
            && !entity.player
            && !entity.server_created
            && entity.flags.script_hash.is_some_and(|hash| hash != 0))
        .then_some(entity.first_owner)?
    }

    pub(crate) fn set_entity_orphan_mode(&self, handle: i32, mode: OrphanMode) {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return;
        };
        if let Some(entity) = world.entities.get_mut(&id) {
            entity.orphan_mode = mode;
            if mode == OrphanMode::DeleteOnFirstOwnerDrop && entity.first_owner_dropped {
                world.mark_removed(id);
            }
        }
    }

    pub(crate) fn set_remote_scene_permission(&self, handle: i32, permission: u8) -> bool {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return false;
        };
        let Some(entity) = world.entities.get_mut(&id) else {
            return false;
        };
        if entity.state == CloneState::Removed {
            return false;
        }
        entity.remote_scene_permission = permission;
        true
    }

    pub(crate) fn set_control_filter_override(&self, handle: i32, ignore: bool) -> bool {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return false;
        };
        let Some(entity) = world.entities.get_mut(&id) else {
            return false;
        };
        if entity.state == CloneState::Removed {
            return false;
        }
        entity.ignores_control_filter = ignore;
        true
    }

    pub(in crate::server::onesync) fn strict_players(&self) -> BTreeSet<u16> {
        let default = self.default_lockdown();
        let world = self.shared();
        world
            .players
            .iter()
            .filter(|(_, player)| world.control_requests_locked(player.bucket, default))
            .map(|(&id, _)| id)
            .collect()
    }

    pub(in crate::server::onesync) fn allows_control_request(
        &self,
        sender: u16,
        id: u16,
        filter: RequestControlFilter,
        settle_ms: i32,
        lockdown: EntityLockdown,
    ) -> bool {
        let world = self.shared();
        let Some(entity) = world.entities.get(&id) else {
            return false;
        };
        if entity.state != CloneState::Visible
            || entity.player
            || world.player_bucket(sender) != Some(entity.bucket)
        {
            return false;
        }
        if entity.ignores_control_filter {
            return true;
        }
        if world.control_requests_locked(entity.bucket, lockdown) {
            return false;
        }
        let player_occupied = is_vehicle(entity.net_type)
            && world
                .vehicle_seats
                .range(
                    VehicleSeat {
                        vehicle: id,
                        index: 0,
                    }..=VehicleSeat {
                        vehicle: id,
                        index: u8::MAX,
                    },
                )
                .any(|(_, occupants)| {
                    occupants
                        .current
                        .and_then(|handle| world.handles.get(&handle))
                        .and_then(|object| world.entities.get(object))
                        .is_some_and(|ped| ped.player && ped.state == CloneState::Visible)
                });
        let settled = entity.created_at.elapsed() >= Duration::from_millis(settle_ms.max(0) as u64);
        filter.allows(player_occupied, settled)
    }

    pub(in crate::server::onesync) fn allows_scene_entities(
        &self,
        sender: u16,
        mut participants: impl Iterator<Item = u16>,
    ) -> bool {
        let world = self.shared();
        participants.all(|id| {
            world.entities.get(&id).is_none_or(|entity| {
                entity.owner == 0 || entity.owner == sender || entity.remote_scene_permission != 0
            })
        })
    }
}
