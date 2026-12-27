use std::time::Instant;

use crate::server::onesync::codec::WireFormat;

use super::{
    CREATION_TIMEOUT, CloneState, Coordinates, CreationKind, Entity, EntityFlags, Health,
    MAX_PENDING_CREATIONS, MAX_PENDING_EVENTS, OrphanMode, PendingCreation, PlayerSync,
    ScriptWorld, ServerSpawn, SpawnKind, TRAIN_TYPE, TrainState, VehicleAppearance, World,
    WorldEvent,
};

fn nearest_player(
    players: impl Iterator<Item = u16>,
    mut distance: impl FnMut(u16) -> f32,
) -> Option<u16> {
    players
        .map(|id| (id, distance(id)))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(id, _)| id)
}

impl ScriptWorld {
    pub(crate) fn reserve_vehicle(&self, position: [f32; 3]) -> Option<(u32, i32, u16)> {
        let (token, handle, target) = self.reserve_near(CreationKind::Vehicle, position)?;
        Some((token, handle, target?))
    }

    pub(crate) fn reserve_object(&self, position: [f32; 3]) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_near(CreationKind::Object, position)
    }

    fn reserve_near(
        &self,
        kind: CreationKind,
        [x, y, z]: [f32; 3],
    ) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_creation(kind, |world| {
            nearest_player(world.players.keys().copied(), |id| {
                world
                    .player_focus_position(id)
                    .map_or(f32::INFINITY, |[a, b, c]| {
                        (x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2)
                    })
            })
        })
    }

    pub(crate) fn reserve_ped_rpc(&self) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_creation(CreationKind::Ped, |world| {
            world
                .players
                .iter()
                .find(|(_, player)| player.ped.is_some())
                .map(|(&id, _)| id)
        })
    }

    fn reserve_creation(
        &self,
        kind: CreationKind,
        select: impl FnOnce(&World) -> Option<u16>,
    ) -> Option<(u32, i32, Option<u16>)> {
        let mut world = self.read();
        let now = Instant::now();
        world
            .pending_creations
            .retain(|_, pending| pending.expires > now);
        if world.pending_creations.len() >= MAX_PENDING_CREATIONS {
            return None;
        }
        let target = select(&world);
        if target.is_none() && !matches!(kind, CreationKind::Ped) {
            return None;
        }
        let token = getrandom::u32().ok()? & 0x7fff_ffff;
        if token == 0 || world.pending_creations.contains_key(&token) {
            return None;
        }
        let handle = world.next_handle;
        world.next_handle = handle.checked_add(1)?;
        world.pending_creations.insert(
            token,
            PendingCreation {
                kind,
                handle,
                owner: target,
                expires: now + CREATION_TIMEOUT,
            },
        );
        Some((token, handle, target))
    }

    pub(crate) fn release_creation(&self, token: u32) {
        self.read().pending_creations.remove(&token);
    }

    pub(crate) fn spawn(
        &self,
        model: u32,
        kind: SpawnKind,
        transform: [f32; 4],
        resource: u32,
    ) -> Option<i32> {
        if self.wire_format() == WireFormat::Rdr3 {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                crate::console::error!(
                    "RedM entities cannot be created on the server. Create them from a client script."
                );
            });
            return None;
        }
        let [x, y, z, heading] = transform;
        if !(-27648.0..27648.0).contains(&x)
            || !(-27648.0..27648.0).contains(&y)
            || !(-1700.0..2716.0).contains(&z)
            || !heading.is_finite()
        {
            return None;
        }
        let mut world = self.read();
        if world.events.len() >= MAX_PENDING_EVENTS {
            return None;
        }
        let handle = world.next_handle;
        let next_handle = handle.checked_add(1)?;
        let random_seed = getrandom::u32().ok()? as u16;
        let object_id = self
            .0
            .objects
            .lock()
            .expect("OneSync object ID lock")
            .reserve_server(|id| world.entities.contains_key(&id))?;
        let uniqifier = world.next_uniqifier;
        world.next_uniqifier = uniqifier.wrapping_add(1);
        world.next_handle = next_handle;
        let creation = world.next_creation;
        world.next_creation += 1;
        world.entities.insert(
            object_id,
            Entity {
                handle,
                object_id,
                owner: 0,
                kind: match kind {
                    SpawnKind::Object { .. } => 3,
                    SpawnKind::Ped => 1,
                    _ => 2,
                },
                bucket: 0,
                player: false,
                first_owner: None,
                first_owner_dropped: false,
                server_created: true,
                net_type: kind.wire_type(),
                wire_type: kind.wire_type(),
                model,
                population: if matches!(kind, SpawnKind::Object { .. }) {
                    0
                } else {
                    7
                },
                velocity: [0.0; 3],
                angular_velocity: [0.0; 3],
                rotation: if super::is_vehicle(kind.wire_type()) {
                    super::super::replication::spawn_rotation(heading)
                } else {
                    [0.0, 0.0, heading]
                },
                desired_heading: if matches!(kind, SpawnKind::Ped) {
                    heading
                } else {
                    0.0
                },
                health: Health::default(),
                flags: EntityFlags {
                    script_hash: Some(resource),
                    ..EntityFlags::default()
                },
                appearance: VehicleAppearance::default(),
                train: (kind.wire_type() == TRAIN_TYPE).then(TrainState::default),
                coordinates: Coordinates {
                    has_position: true,
                    position: [x, y, z],
                    parent: None,
                    seat: None,
                },
                player_sync: PlayerSync::default(),
                last_vehicle: None,
                mount: None,
                creation,
                culling_radius_squared: 0.0,
                orphan_mode: OrphanMode::Default,
                remote_scene_permission: 0,
                ignores_control_filter: false,
                state: CloneState::Visible,
                created_at: Instant::now(),
                script_delete_requested: false,
            },
        );
        world.handles.insert(handle, object_id);
        world.server_spawns.insert(
            object_id,
            ServerSpawn {
                object_id,
                model,
                kind,
                transform,
                resource,
                uniqifier,
                random_seed,
            },
        );
        world.events.push_back(WorldEvent::ServerCreated(handle));
        self.0.changed.notify_one();
        Some(handle)
    }

    pub(in crate::server::onesync) fn take_server_spawns(&self) -> Vec<ServerSpawn> {
        std::mem::take(&mut self.read().server_spawns)
            .into_values()
            .collect()
    }
}

#[cfg(test)]
mod reserve_near_tests;
