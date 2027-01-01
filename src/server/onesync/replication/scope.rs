use std::{
    cell::OnceCell,
    collections::HashSet,
    sync::LazyLock,
    time::{Duration, Instant},
};

use crate::hash::rage_hash;

use super::{
    BOAT_TYPE, BTreeMap, BTreeSet, CameraFocus, Entity, Footing, Motion, OBJECT_TYPE, Ordering,
    PLAYER_TYPE, Recipient, Replication, STREAM_IN_DISTANCE, STREAM_OUT_DISTANCE, ScriptEntity,
    StreamScope, Turn, View, World,
    collision::{CollisionMap, MapView},
    is_ped, is_vehicle,
    redm::{self, Place},
};

const TICK_MILLIS: u64 = 20;

static LARGE_VEHICLES: LazyLock<HashSet<u32>> = LazyLock::new(|| {
    include_str!("large_vehicles.txt")
        .lines()
        .map(|name| rage_hash(name.bytes()))
        .collect()
});

pub(super) struct CameraReach {
    pub(super) distance: f32,
    pub(super) height: f32,
}

impl CameraReach {
    pub(super) fn of(vehicle: Option<&Entity>) -> Self {
        let (distance, height) = match vehicle.map(|entity| entity.entity_type) {
            None => (6.5, 6.0),
            Some(0 | 1 | 12) if vehicle.is_some_and(Entity::is_large) => (30.0, 28.0),
            Some(0 | 1 | 12) => (14.0, 13.0),
            Some(4) => (36.0, 32.0),
            Some(9) => (75.0, 66.0),
            Some(_) => (24.0, 22.0),
        };
        Self { distance, height }
    }

    fn limit(&self, focus: [f32; 3], camera: [f32; 3]) -> [f32; 3] {
        let offset @ [x, y, z] = std::array::from_fn(|axis| camera[axis] - focus[axis]);
        let scale = (self.distance / x.hypot(y).hypot(z)).min(self.height / z.max(self.height));
        if scale >= 1.0 {
            return camera;
        }
        std::array::from_fn(|axis| focus[axis] + offset[axis] * scale)
    }
}

pub(super) struct Spot {
    position: Option<[f32; 3]>,
    pub(super) flat_distance: Option<f32>,
    distance: Option<f32>,
}

#[derive(Clone, Copy)]
pub(super) struct FogCamera {
    vehicle: Option<u16>,
    offset: [f32; 3],
    received: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct Sight {
    vehicle: Option<u16>,
    heading: Option<f32>,
    ahead: Option<[f32; 3]>,
}

fn point_ahead(map: MapView, motion: Option<Motion>, now: u64, from: [f32; 3]) -> Option<[f32; 3]> {
    let [x, y, z] = motion?.offset(now)?;
    let beside = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [(x * cos - y * sin) * cos, (x * sin + y * cos) * cos, 0.0]
    };
    [[x, y, z], [x, y, 0.0], [x * 0.5, y * 0.5, z * 0.5]]
        .into_iter()
        .chain([30.0, -30.0, 60.0, -60.0].map(beside))
        .map(|step| std::array::from_fn(|axis| from[axis] + step[axis]))
        .find(|&point| map.clear_segment(from, point))
}

pub(super) fn eye_position([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, z + 0.65]
}

impl Entity {
    fn is_large(&self) -> bool {
        let (model, _) = self.tree.model_and_population(self.entity_type);
        LARGE_VEHICLES.contains(&model)
    }

    pub(super) fn seated_in(&self, entities: &BTreeMap<u16, Entity>) -> Option<u16> {
        let vehicle = self.tree.player_vehicle()?;
        is_vehicle(entities.get(&vehicle)?.entity_type).then_some(vehicle)
    }

    pub(super) fn map_prop_position(&self) -> Option<[f32; 3]> {
        (self.entity_type == OBJECT_TYPE)
            .then(|| self.tree.map_prop_position())
            .flatten()
    }

    pub(super) fn stream_position(
        &self,
        entities: &BTreeMap<u16, Entity>,
        fog: bool,
    ) -> Option<[f32; 3]> {
        if fog
            && self.entity_type == PLAYER_TYPE
            && let Some(vehicle) = self.seated_in(entities)
        {
            return entities.get(&vehicle)?.position_3d();
        }
        if let Some(tree) = self.tree.redm
            && let Place::Attached(parent, offset) = self.tree.redm_place(tree)
        {
            let parent = entities
                .get(&parent)
                .filter(|parent| parent.entity_type != self.entity_type)
                .and_then(Entity::position_3d);
            return Some(parent.map_or(redm::NO_POSITION, |base| {
                std::array::from_fn(|axis| base[axis] + offset[axis])
            }));
        }
        self.position_3d()
    }
}

impl Recipient {
    pub(super) fn fog_origin(&self, map: MapView) -> Option<[f32; 3]> {
        let eye = eye_position(self.focus?);
        Some(*self.fog_origin.get_or_init(|| {
            self.fog_cameras
                .into_iter()
                .flatten()
                .find(|&point| map.clear_segment(eye, point))
                .unwrap_or(eye)
        }))
    }

    pub(super) fn fog_ahead(&self, map: MapView, now: u64) -> Option<[f32; 3]> {
        *self.fog_ahead.get_or_init(|| {
            let origin = self.fog_origin(map)?;
            let eye = eye_position(self.focus?);
            let turned = self
                .fog_turned
                .filter(|&point| map.clear_segment(eye, point));
            point_ahead(map, self.motion, now, turned.unwrap_or(origin)).or(turned)
        })
    }

    pub(super) fn spot(&self, position: Option<[f32; 3]>) -> Spot {
        let Some([x, y, z]) = position else {
            return Spot {
                position,
                flat_distance: None,
                distance: None,
            };
        };
        let distances = |[a, b, c]: [f32; 3]| {
            let flat = (a - x).powi(2) + (b - y).powi(2);
            (flat, flat + (c - z).powi(2))
        };
        let focus = self.focus.map(distances);
        let camera = self.camera_position.map(distances);
        let (flat_distance, distance) = match (focus, camera) {
            (Some((flat, full)), Some((other_flat, other_full))) => {
                (Some(flat.min(other_flat)), Some(full.min(other_full)))
            }
            (focus, camera) => focus.or(camera).unzip(),
        };
        Spot {
            position,
            flat_distance,
            distance,
        }
    }

    fn sees(&self, position: [f32; 3], radius: f32) -> bool {
        let [x, y, z] = self.camera_position.unwrap_or_default();
        let View {
            yaw: (sin_yaw, cos_yaw),
            pitch: (sin_pitch, cos_pitch),
        } = self.view;
        let [dx, dy, dz] = [position[0] - x, position[1] - y, position[2] - z];
        let horizontal = cos_yaw * dx + sin_yaw * dy;
        let vertical = -sin_yaw * dx + cos_yaw * dy;
        let forward = sin_pitch * vertical - cos_pitch * dz;
        let up = cos_pitch * vertical + sin_pitch * dz;
        let projection = 1.0 / 45.0_f32.tan();

        up.abs() * projection <= forward + radius
            && horizontal.abs() * projection / (4.0 / 3.0) <= forward + radius
            && forward * (2000.0 / 999.9) >= 200.0 / 999.9 - radius
            && forward * (0.2 / 999.9) <= 200.0 / 999.9 + radius
    }
}

impl StreamScope<'_> {
    pub(super) fn radius(&self, recipient: &Recipient, object: u16) -> Option<f32> {
        self.world?.culling_radius_squared(recipient.id, object)
    }

    pub(super) fn position_allows(
        &self,
        recipient: &Recipient,
        spot: &Spot,
        radius: Option<f32>,
        known: bool,
    ) -> bool {
        let Some([x, y, _]) = spot.position else {
            return true;
        };
        let limit = if known {
            STREAM_OUT_DISTANCE
        } else {
            STREAM_IN_DISTANCE
        };
        spot.flat_distance.is_none_or(|distance| match radius {
            Some(radius) => distance.partial_cmp(&radius) == Some(Ordering::Less),
            None => distance <= limit.powi(2),
        }) || self.owns_sector(recipient, [x, y])
    }

    fn owns_sector(&self, recipient: &Recipient, position: [f32; 2]) -> bool {
        self.population.is_some_and(|population| {
            population.owns_sector(recipient.id, recipient.bucket, position)
        })
    }

    pub(super) fn beyond_streaming(&self, recipient: &Recipient, position: [f32; 3]) -> bool {
        let [x, y, _] = position;
        !recipient.custom_radius
            && recipient
                .spot(Some(position))
                .flat_distance
                .is_some_and(|distance| distance > STREAM_OUT_DISTANCE.powi(2))
            && !self.owns_sector(recipient, [x, y])
    }

    pub(super) fn position(&self, object: u16, entity: &Entity) -> Option<[f32; 3]> {
        self.index.map_or_else(
            || entity.stream_position(self.entities, self.settings.fog_of_war),
            |index| index.position(object),
        )
    }

    fn sight(&self, object: u16, entity: &Entity) -> Option<Sight> {
        self.index.map_or_else(
            || self.decode_sight(object, entity),
            |index| {
                *index
                    .sight(object)
                    .get_or_init(|| self.decode_sight(object, entity))
            },
        )
    }

    fn decode_sight(&self, object: u16, entity: &Entity) -> Option<Sight> {
        let vehicle = if entity.entity_type == PLAYER_TYPE {
            entity.seated_in(self.entities)
        } else if self.occupied.contains(&object) {
            Some(object)
        } else {
            return None;
        };
        let heading = vehicle
            .and_then(|vehicle| self.entities.get(&vehicle))
            .filter(|car| car.entity_type == 0)
            .and_then(|car| car.tree.entity_rotation())
            .map(|rotation| rotation[2]);
        let mover = vehicle
            .and_then(|vehicle| self.entities.get(&vehicle))
            .unwrap_or(entity);
        let ahead = self
            .collision
            .zip(mover.position_3d())
            .and_then(|(map, position)| point_ahead(map, mover.motion, self.now_millis, position));
        Some(Sight {
            vehicle,
            heading,
            ahead,
        })
    }

    pub(super) fn relevant(
        &self,
        recipient: &Recipient,
        object: u16,
        entity: &Entity,
        position: Option<[f32; 3]>,
        state: Option<&ScriptEntity>,
        known: bool,
    ) -> Option<bool> {
        let mut radius = None;
        if self.world.is_some() {
            let (bucket, own_radius) = state?.scope();
            if bucket != Some(recipient.bucket) {
                return None;
            }
            radius = own_radius.or(recipient.radius);
        }
        let source = (entity.owner, entity.entity_type);
        let spot = recipient.spot(position);
        self.in_range(recipient, object, source, &spot, radius, known)
            .filter(|_| self.in_sight(recipient, object, entity, position, known))
    }

    pub(super) fn in_range(
        &self,
        recipient: &Recipient,
        object: u16,
        (owner, kind): (u16, u8),
        spot: &Spot,
        radius: Option<f32>,
        known: bool,
    ) -> Option<bool> {
        if recipient.id != owner && recipient.hidden.contains(&object) {
            return None;
        }
        let player = kind == PLAYER_TYPE;
        if !self.settings.distance_culling
            || self.position_allows(recipient, spot, radius, known)
            || recipient.id == owner && player
        {
            return Some(false);
        }
        (!self.big && (player || !self.settings.vehicle_culling && self.occupied.contains(&object)))
            .then_some(true)
    }

    pub(super) fn in_sight(
        &self,
        recipient: &Recipient,
        object: u16,
        entity: &Entity,
        position: Option<[f32; 3]>,
        known: bool,
    ) -> bool {
        if !self.settings.fog_of_war || recipient.id == entity.owner || recipient.bypasses_fog {
            return true;
        }
        let Some(sight) = self.sight(object, entity) else {
            return true;
        };
        (sight.vehicle.is_some() && sight.vehicle == recipient.vehicle)
            || recipient.settled
                && self
                    .exposed(recipient, object, position, sight, known)
                    .unwrap_or(false)
    }

    fn exposed(
        &self,
        recipient: &Recipient,
        object: u16,
        position: Option<[f32; 3]>,
        sight: Sight,
        known: bool,
    ) -> Option<bool> {
        let map = self.collision?;
        let target = position?;
        let camera = recipient.fog_origin(map)?;
        let camera_ahead = recipient.fog_ahead(map, self.now_millis);
        let moving = sight.ahead.is_some() || camera_ahead.is_some();
        if moving
            && map.target_visible(
                camera_ahead.unwrap_or(camera),
                sight.ahead.unwrap_or(target),
                sight.heading,
            )
        {
            return Some(true);
        }
        let turn = self.now_millis / TICK_MILLIS + u64::from(recipient.id) + u64::from(object);
        let (from, to) = match turn % 3 {
            1 if moving => (None, sight.ahead),
            2 if moving => (camera_ahead, None),
            _ if sight.vehicle.is_none() => {
                let eye = eye_position(recipient.focus?);
                return Some(map.player_visible(camera, eye, target, known));
            }
            _ => (None, None),
        };
        Some(map.target_visible(from.unwrap_or(camera), to.unwrap_or(target), sight.heading))
    }

    pub(super) fn sync_delay(
        &self,
        recipient: &Recipient,
        kind: u8,
        spot: &Spot,
        player_or_vehicle: bool,
    ) -> u64 {
        let mut delay = 50;
        let Some(position) = spot.position else {
            return delay;
        };
        let distance = spot.distance;
        if !player_or_vehicle && self.settings.radius_frequency {
            if distance.is_some_and(|distance| distance > 500.0_f32.powi(2)) {
                return 500;
            }
            if distance.is_some_and(|distance| distance > 250.0_f32.powi(2)) {
                return 250;
            }
            let radius = match kind {
                ped if is_ped(ped) => 2.5,
                BOAT_TYPE | 4 | 9 => 15.0,
                _ => 5.0,
            };
            if !recipient.sees(position, radius) {
                delay = 150;
            }
        }
        if (player_or_vehicle || self.settings.radius_frequency)
            && distance.is_some_and(|distance| distance < 35.0_f32.powi(2))
        {
            delay /= 4;
        }
        delay
    }
}

impl Replication {
    pub(in crate::server::onesync) fn report_latency(&mut self, id: u16, millis: u64) {
        if let Some(player) = self.players.get_mut(&id) {
            player.latency = millis;
        }
    }

    pub(in crate::server::onesync) fn report_camera(&mut self, id: u16, payload: &[u8]) {
        if !(self.settings.fog_of_war || self.settings.shot_check) || payload.len() > 40 {
            return;
        }
        let Ok((net_id, x, y, z)) = rmp_serde::from_slice::<(i32, f32, f32, f32)>(payload) else {
            return;
        };
        let vehicle = match net_id {
            -1 => None,
            1..=65535 => Some(net_id as u16),
            _ => return,
        };
        if let Some(player) = self.players.get_mut(&id)
            && player.entity_id.is_some()
            && [x, y, z].iter().all(|v| v.is_finite())
        {
            player.fog_camera = Some(FogCamera {
                vehicle,
                offset: [x, y, z],
                received: Instant::now(),
            });
        }
    }

    fn fog_cameras(
        &self,
        id: u16,
        vehicle: Option<u16>,
        focus: [f32; 3],
        synced: Option<[f32; 3]>,
        now: u64,
    ) -> [Option<[f32; 3]>; 3] {
        let player = &self.players[&id];
        let offset = player
            .fog_camera
            .filter(|sample| {
                sample.vehicle == vehicle && sample.received.elapsed() < Duration::from_millis(600)
            })
            .map(|sample| sample.offset);
        let turned = offset
            .zip(player.turn.as_ref())
            .and_then(|(offset, turn)| turn.ahead(offset, player.latency, now));
        let place = |offset: [f32; 3]| std::array::from_fn(|i| focus[i] + offset[i]);
        let reach = CameraReach::of(vehicle.and_then(|vehicle| self.entities.get(&vehicle)));
        [offset.map(place), synced, turned.map(place)]
            .map(|camera| camera.map(|point| reach.limit(focus, point)))
    }

    pub(super) fn own_camera_distance(&self, id: u16) -> Option<f32> {
        let camera = self.players[&id].fog_camera.as_ref()?;
        let [x, y, z] = camera.offset;
        (camera.received.elapsed() < Duration::from_millis(600)).then(|| x.hypot(y).hypot(z))
    }

    pub(super) fn trusted_vehicle(&self, id: u16) -> Option<u16> {
        self.player_vehicle(id).filter(|&vehicle| {
            !self.settings.fog_of_war
                || self.entities[&vehicle].owner == id
                || self.has_seen_entity(id, vehicle)
        })
    }

    pub(super) fn focus(&self, id: u16, vehicle: Option<u16>) -> Option<[f32; 3]> {
        vehicle
            .and_then(|vehicle| self.entities.get(&vehicle))
            .and_then(Entity::position_3d)
            .or_else(|| {
                self.entities
                    .get(&self.players[&id].entity_id?)?
                    .position_3d()
            })
    }

    pub(super) fn follow_players(&mut self, now: u64) {
        if let Some(map) = &mut self.collision {
            map.trim();
        }
        if !self.settings.fog_of_war && !self.settings.shot_check {
            return;
        }
        if self.settings.shot_check {
            self.follow_shooters(now);
        }
        if !self.settings.fog_of_war {
            return;
        }
        let places: Vec<_> = self
            .players
            .keys()
            .filter_map(|&id| {
                let vehicle = self.trusted_vehicle(id);
                Some((id, vehicle.is_some(), self.focus(id, vehicle)?))
            })
            .collect();
        for (id, driving, position) in places {
            let Some(player) = self.players.get_mut(&id) else {
                continue;
            };
            if let Some(camera) = &player.fog_camera {
                Turn::track(&mut player.turn, camera.offset, now);
            }
            let map = self.collision.as_ref().map(CollisionMap::view);
            player
                .footing
                .get_or_insert_with(|| Footing::new(position, now))
                .step(position, now, driving, |from, to| {
                    map.is_none_or(|map| map.clear_segment(eye_position(from), eye_position(to)))
                });
        }
    }

    pub(super) fn recipient(&self, id: u16, world: Option<&World>, now: u64) -> Recipient {
        let player = self.players[&id]
            .entity_id
            .and_then(|object| self.entities.get(&object));
        let vehicle = self.trusted_vehicle(id);
        let focus = self.focus(id, vehicle);
        let camera = player.and_then(|entity| entity.tree.camera());
        let camera_position = camera.and_then(|camera| match camera.focus {
            CameraFocus::Player => focus,
            CameraFocus::Absolute(point) => Some(point),
            CameraFocus::Offset([x, y, z]) => focus.map(|[a, b, c]| [a + x, b + y, c + z]),
        });
        let [reported, synced, fog_turned] = if self.settings.fog_of_war || self.settings.shot_check
        {
            let synced = camera_position
                .filter(|_| camera.is_some_and(|c| !matches!(c.focus, CameraFocus::Player)));
            focus.map_or_else(Default::default, |pos| {
                self.fog_cameras(id, vehicle, pos, synced, now)
            })
        } else {
            Default::default()
        };
        Recipient {
            id,
            bucket: world
                .and_then(|world| world.player_bucket(id))
                .unwrap_or_default(),
            focus,
            camera_position,
            view: {
                let [pitch, _, yaw] = camera.map(|camera| camera.rotation).unwrap_or_default();
                View {
                    yaw: yaw.sin_cos(),
                    pitch: pitch.sin_cos(),
                }
            },
            custom_radius: world.is_some_and(|world| world.custom_player_radius(id)),
            radius: world.and_then(|world| world.player_radius_squared(id)),
            bypasses_fog: world.is_some_and(|world| world.bypasses_fog(id)),
            hidden: self.hidden_objects(id, world),
            fog_cameras: [reported, synced],
            fog_turned,
            fog_origin: OnceCell::new(),
            fog_ahead: OnceCell::new(),
            motion: vehicle
                .and_then(|vehicle| self.entities.get(&vehicle))
                .or(player)
                .and_then(|entity| entity.motion),
            settled: self.players[&id]
                .footing
                .as_ref()
                .is_none_or(|footing| footing.settled(now)),
            vehicle,
        }
    }

    fn hidden_objects(&self, observer: u16, world: Option<&World>) -> Vec<u16> {
        let Some(world) = world else {
            return Vec::new();
        };
        let mut objects = Vec::new();
        for id in world.hidden_players().filter(|&id| id != observer) {
            let Some(player) = self.players.get(&id) else {
                continue;
            };
            let own_vehicle = self.player_vehicle(observer);
            objects.extend(player.entity_id);
            let vehicle = self.player_vehicle(id).filter(|&vehicle| {
                own_vehicle != Some(vehicle)
                    && !self.players.keys().any(|&other| {
                        self.player_vehicle(other) == Some(vehicle) && !world.player_hidden(other)
                    })
            });
            objects.extend(vehicle);
        }
        objects
    }

    pub(super) fn occupied_vehicles(&self) -> BTreeSet<u16> {
        self.players
            .keys()
            .filter_map(|&id| self.player_vehicle(id))
            .collect()
    }
}
