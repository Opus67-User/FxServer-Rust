use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

use crate::{
    config::{BlockList, StartupState},
    server::onesync::control::SERVER_OBJECT_SLOT,
};

use super::{
    BagId, CloneState, DisplacedPed, Entity, EntityAdmissionError, EntityData, MAX_PENDING_EVENTS,
    ObjectIdCounts, OrphanMode, PLAYER_TYPE, PROJECTILE_TYPE, PedHealthChange, RemovedEntity,
    ScriptWorld, TRAIN_TYPE, WorldEvent, is_ped, is_vehicle, redm_number,
};

impl ScriptWorld {
    pub(crate) fn request_entity_deletion(&self, handle: i32) {
        let mut world = self.read();
        world.request_entity_deletion(handle);
    }

    pub(crate) fn clear_area(&self, [x1, y1, x2, y2]: [f32; 4]) {
        let mut world = self.read();
        let matches: Vec<_> = world
            .entities
            .values()
            .filter(|entity| !entity.player && entity.state != CloneState::Removed)
            .filter_map(|entity| {
                let [x, y, _] = world.entity_position(entity);
                (x >= x1 && y >= y1 && x < x2 && y < y2).then_some(entity.handle)
            })
            .collect();
        for handle in matches {
            world.request_entity_deletion(handle);
        }
    }

    pub(crate) fn object_id_counts(&self) -> (ObjectIdCounts, BTreeMap<u16, ObjectIdCounts>) {
        let world = self.shared();
        let objects = self.0.objects.lock().expect("OneSync object ID lock");
        let mut global = ObjectIdCounts {
            used: world.entities.len(),
            sent: 0,
        };
        let mut clients: BTreeMap<u16, ObjectIdCounts> = BTreeMap::new();
        for (id, reservation) in objects.reservations() {
            let entity = world.entities.get(&id);
            let owner = if reservation == SERVER_OBJECT_SLOT {
                let Some(entity) = entity else {
                    continue;
                };
                entity.owner
            } else {
                reservation
            };
            global.sent += 1;
            if owner != 0 {
                let counts = clients.entry(owner).or_default();
                counts.sent += 1;
                counts.used += usize::from(entity.is_some());
            }
        }
        (global, clients)
    }

    pub(crate) fn delete_train(&self, handle: i32) {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return;
        };
        let Some(initial) = world.entity(id).copied() else {
            return;
        };
        world.mark_removed(id);
        let Some(state) = initial.train else {
            return;
        };
        let next = if state.is_engine {
            state.backward
        } else {
            state.engine
        };
        if !state.is_engine && next == id {
            return;
        }
        let mut visited = BTreeSet::new();
        let mut cursor = next;
        while cursor != 0 && visited.insert(cursor) {
            let Some(carriage) = world
                .entity(cursor)
                .copied()
                .filter(|entity| entity.net_type == TRAIN_TYPE)
            else {
                break;
            };
            world.mark_removed(cursor);
            cursor = carriage.train.map_or(0, |train| train.backward);
        }
    }

    pub(in crate::server::onesync) fn add_entity(
        &self,
        object_id: u16,
        owner: u16,
        entity_type: u8,
        creation_token: u32,
        data: EntityData,
    ) -> Result<Option<DisplacedPed>, EntityAdmissionError> {
        let default_lockdown = self.default_lockdown();
        let blocked = entity_type != PLAYER_TYPE && self.blocks_model(data.model);
        let mut world = self.read();
        if world.events.len() >= MAX_PENDING_EVENTS {
            return Err(EntityAdmissionError::Unavailable);
        }
        let bucket = world
            .player_bucket(owner)
            .ok_or(EntityAdmissionError::Unavailable)?;
        let reserved = world
            .pending_creations
            .get(&creation_token)
            .filter(|pending| pending.expires > Instant::now());
        let player = entity_type == PLAYER_TYPE;
        let lockdown = world.entity_lockdown(bucket, default_lockdown);
        if !player && !world.admits(lockdown, &data, reserved.is_some()) {
            return Err(EntityAdmissionError::Lockdown);
        }
        if blocked && reserved.is_none() {
            return Err(EntityAdmissionError::BlockedModel);
        }
        let handle = match reserved {
            Some(pending)
                if pending.owner.is_none_or(|target| target == owner)
                    && pending.kind.accepts(entity_type) =>
            {
                let handle = pending.handle;
                world.pending_creations.remove(&creation_token);
                handle
            }
            Some(_) => return Err(EntityAdmissionError::Unavailable),
            None => {
                let handle = world.next_handle;
                world.next_handle = handle
                    .checked_add(1)
                    .ok_or(EntityAdmissionError::Unavailable)?;
                handle
            }
        };
        let kind = match entity_type {
            ped if is_ped(ped) => 1,
            3 | 5 | 7 | PROJECTILE_TYPE => 3,
            vehicle if is_vehicle(vehicle) => 2,
            _ => 0,
        };
        let creation = world.next_creation;
        world.next_creation += 1;
        let wire_type = if world.redm {
            redm_number(entity_type)
        } else {
            entity_type
        };
        world.entities.insert(
            object_id,
            Entity {
                handle,
                object_id,
                owner,
                first_owner: Some(owner),
                kind,
                net_type: entity_type,
                wire_type,
                mount: data.mount,
                bucket,
                model: data.model,
                population: data.population,
                velocity: data.velocity,
                angular_velocity: data.angular_velocity,
                rotation: data.rotation,
                desired_heading: data.desired_heading,
                health: data.health,
                flags: data.flags,
                appearance: data.appearance,
                train: data.train,
                player,
                culling_radius_squared: 0.0,
                first_owner_dropped: false,
                server_created: false,
                orphan_mode: OrphanMode::Default,
                remote_scene_permission: 0,
                ignores_control_filter: false,
                state: CloneState::Pending,
                script_delete_requested: false,
                creation,
                created_at: Instant::now(),
                coordinates: data.coordinates,
                player_sync: data.player_sync,
                last_vehicle: data.exiting_vehicle,
            },
        );
        world.handles.insert(handle, object_id);
        let displaced = world.update_seat(handle, None, data.coordinates.seat);
        if player && let Some(state) = world.players.get_mut(&owner) {
            state.ped = Some(object_id);
            state.last_ped = None;
        }
        world.events.push_back(WorldEvent::Creating(handle));
        self.0.changed.notify_one();
        Ok(displaced)
    }

    fn blocks_model(&self, model: u32) -> bool {
        self.0
            .config
            .as_ref()
            .is_some_and(|config| StartupState::read(config).blocks(BlockList::Models, model))
    }

    pub(in crate::server::onesync) fn update_entity(
        &self,
        object_id: u16,
        data: EntityData,
    ) -> Option<DisplacedPed> {
        let mut world = self.read();
        let entity = world.entities.get_mut(&object_id)?;
        let replaced = entity.model != data.model && !entity.player && !entity.server_created;
        let previous = entity.coordinates.seat;
        let current = data.coordinates.seat;
        if current.is_none() {
            entity.last_vehicle = data
                .exiting_vehicle
                .or(previous.map(|seat| seat.vehicle))
                .or(entity.last_vehicle);
        }
        entity.coordinates = data.coordinates;
        entity.mount = data.mount;
        entity.model = data.model;
        entity.population = data.population;
        entity.velocity = data.velocity;
        entity.angular_velocity = data.angular_velocity;
        entity.rotation = data.rotation;
        entity.desired_heading = data.desired_heading;
        let old = std::mem::replace(&mut entity.health, data.health);
        entity.flags = data.flags;
        entity.appearance = data.appearance;
        entity.player_sync = data.player_sync;
        entity.train = data.train;
        let handle = entity.handle;
        let new = data.health;
        if entity.kind == 1
            && entity.state != CloneState::Removed
            && old.maximum != 0
            && (old.current, old.armour) != (new.current, new.armour)
            && world.events.len() < MAX_PENDING_EVENTS / 2
        {
            world
                .events
                .push_back(WorldEvent::PedHealth(PedHealthChange {
                    ped: handle,
                    old_health: old.current,
                    health: new.current,
                    old_armour: old.armour,
                    armour: new.armour,
                    damage_source: new.damage_source,
                    weapon: new.cause_of_death,
                }));
            self.0.changed.notify_one();
        }
        let displaced = world.update_seat(handle, previous, current);
        drop(world);
        if replaced && self.blocks_model(data.model) {
            self.request_entity_deletion(handle);
        }
        displaced
    }

    #[cfg(test)]
    pub(crate) fn test_peds(&self) -> [i32; 2] {
        self.add_player(1);
        [3, 4].map(|id| {
            self.add_entity(id, 1, 6, 0, EntityData::default()).unwrap();
            self.entity_for_object(id).unwrap().handle
        })
    }

    #[cfg(test)]
    pub(crate) fn test_player(&self, id: u16, position: [f32; 3]) {
        self.add_player(id);
        let coordinates = super::Coordinates {
            position,
            has_position: true,
            ..super::Coordinates::default()
        };
        let data = EntityData {
            coordinates,
            ..EntityData::default()
        };
        self.add_entity(100 + id, id, super::PLAYER_TYPE, 0, data)
            .unwrap();
    }

    #[cfg(test)]
    pub(crate) fn test_health(&self, id: u16, current: i32, armour: i32, damage_source: u16) {
        self.update_entity(
            id,
            EntityData {
                health: super::Health {
                    current,
                    maximum: 200,
                    armour,
                    cause_of_death: 2_725_352_035_u32 as i32,
                    damage_source,
                    ..super::Health::default()
                },
                ..EntityData::default()
            },
        );
    }

    pub(in crate::server::onesync) fn transfer_entity(&self, object_id: u16, owner: u16) {
        if let Some(entity) = self.read().entities.get_mut(&object_id) {
            entity.owner = owner;
        }
    }

    pub(in crate::server::onesync) fn remove_entity(&self, object_id: u16) {
        let mut world = self.read();
        world.server_spawns.remove(&object_id);
        if let Some(mut entity) = world.entities.remove(&object_id) {
            world.update_seat(entity.handle, entity.coordinates.seat, None);
            if entity.player {
                entity = world.freeze_ped(entity);
            } else {
                entity.coordinates.position = world.entity_position(&entity);
            }
            if entity.kind == 2 {
                world
                    .vehicle_seats
                    .retain(|seat, _| seat.vehicle != object_id);
                for ped in world
                    .entities
                    .values_mut()
                    .filter(|entity| entity.kind == 1)
                {
                    if ped
                        .coordinates
                        .seat
                        .is_some_and(|seat| seat.vehicle == object_id)
                    {
                        ped.coordinates.seat = None;
                    }
                    if ped.last_vehicle == Some(object_id) {
                        ped.last_vehicle = None;
                    }
                    if ped.player_sync.vehicle == Some(object_id) {
                        ped.player_sync.vehicle = None;
                    }
                }
            }
            world.handles.remove(&entity.handle);
            if let Some(player) = world.players.get_mut(&entity.owner)
                && player.ped == Some(object_id)
            {
                player.ped = None;
                player.last_ped = Some(Arc::new(entity));
            }
            if world.events.len() < MAX_PENDING_EVENTS {
                if entity.state == CloneState::Removed {
                    world.pending_removed_handles.insert(entity.handle);
                }
                let bags = world.bags.detach(BagId::Entity(object_id));
                world
                    .events
                    .push_back(WorldEvent::Removed(Box::new(RemovedEntity {
                        entity,
                        bags,
                    })));
                self.0.changed.notify_one();
            } else {
                world.bags.remove(BagId::Entity(object_id));
            }
        }
    }

    pub(crate) fn with_removed_entity<T>(
        &self,
        removed: Box<RemovedEntity>,
        dispatch: impl FnOnce(i32) -> T,
    ) -> T {
        let handle = removed.entity.handle;
        let previous = {
            let mut world = self.read();
            world.pending_removed_handles.remove(&handle);
            world.removing.replace(removed)
        };
        let result = dispatch(handle);
        self.read().removing = previous;
        result
    }

    pub(crate) fn resolve_creation(&self, handle: i32, allowed: bool) -> bool {
        let mut world = self.read();
        let Some(object) = world.handles.get(&handle).copied() else {
            return false;
        };
        let entity = world
            .entities
            .get_mut(&object)
            .expect("mapped OneSync entity");
        if entity.state != CloneState::Pending {
            return false;
        }
        entity.state = if allowed || entity.player {
            CloneState::Visible
        } else {
            CloneState::Removed
        };
        if entity.state == CloneState::Removed {
            world.rejected.push(object);
        }
        allowed
    }

    pub(crate) fn disown_entity(&self, handle: i32) -> bool {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return false;
        };
        let Some(entity) = world
            .entities
            .get_mut(&id)
            .filter(|entity| entity.state != CloneState::Removed)
        else {
            return false;
        };
        if entity.owner == 0 {
            entity.flags.script_hash = Some(0);
            if let Some(spawn) = world.server_spawns.get_mut(&id) {
                spawn.resource = 0;
            } else {
                world.disowned.insert(id);
            }
        }
        true
    }

    pub(in crate::server::onesync) fn take_disowned(&self) -> BTreeSet<u16> {
        std::mem::take(&mut self.read().disowned)
    }

    pub(in crate::server::onesync) fn take_script_removals(&self) -> Vec<u16> {
        let mut world = self.read();
        for handle in std::mem::take(&mut world.pending_script_deletions) {
            if let Some(id) = world.handles.get(&handle).copied() {
                world.mark_removed(id);
            }
        }
        std::mem::take(&mut world.rejected)
            .into_iter()
            .filter(|id| {
                world
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.state == CloneState::Removed)
            })
            .collect()
    }
}
