use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, FRAC_PI_4},
    sync::{Arc, Mutex},
};

use super::{
    Entity, NodeData, PLAYER_TREE, PLAYER_TYPE, Recipient, Replication, SyncTree, World,
    bits::BitOutput,
    collision::{CollisionMap, MapView},
    control::ObjectIds,
    frames::usable_slots,
    scope::eye_position,
    server_spawns::{node, offset, sector_axis},
};
use crate::server::onesync::world::DecoySupport;

const SAMPLE_MILLIS: u64 = 500;
const SEARCH_MILLIS: u64 = 1000;
const REFRESH_MILLIS: u64 = 200;
const DELIVERY_MILLIS: u64 = 1000;
const FRESH_MILLIS: u64 = 300;
const LONGEST_STEP_MILLIS: u64 = 100;
const LOOK_MILLIS: u64 = 400;
const MAX_SPOTS: usize = 512;
const PLACES_PER_SEARCH: usize = 8;
const SPOT_SIZE: f32 = 4.0;
const SPOT_RANGE: f32 = 150.0;
const NEAREST: f32 = 15.0;
const FARTHEST: f32 = 60.0;
const TOO_NEAR: f32 = 10.0;
const TOO_FAR: f32 = 90.0;
const PLAYER_GAP: f32 = 5.0;
const CAMERA_REACH: f32 = 8.0;
const FLOOR_DEPTH: f32 = 1.6;
const EXTRA_MARGIN: f32 = 1.5;
const CHOOSE_REACH: f32 = 4.5;
const HOLD_REACH: f32 = 3.0;
const MIN_OFF_VIEW: f32 = 20.0;
const MIN_LOOK_ANGLE: f32 = 2.0;
const BODY_RADIUS: f32 = 0.4;
const KEPT_NODES: [usize; 12] = [0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
const DYNAMIC_STATE: usize = 2;
const ORIENTATION: usize = 17;
const TASKS: usize = 19;
const SECTOR: usize = 28;
const SECTOR_OFFSET: usize = 29;
const NAMES: [&str; 8] = [
    "Alex", "Sam", "Max", "Robin", "Charlie", "Toni", "Kim", "Jamie",
];

pub(super) struct Decoy {
    pub(super) id: u16,
    pub(super) object: u16,
    pub(super) entity: Option<Entity>,
    pub(super) phase: Phase,
    pub(super) spots: BTreeMap<[i32; 3], Spot>,
    fixed: Option<Spot>,
    name: Arc<str>,
    uniqifier: u16,
    ends: u64,
    bucket: i32,
    seen: BTreeMap<u16, [f32; 3]>,
    sampled: u64,
    stepped: u64,
}

pub(super) enum Phase {
    Waiting(u64),
    Round(Round),
}

pub(super) struct Round {
    pub(super) place: [f32; 3],
    pub(super) real: bool,
    pub(super) started: u64,
    pub(super) ends: u64,
    pub(super) gaze: u64,
    refreshed: u64,
}

#[derive(Clone)]
pub(super) struct Spot {
    pub(super) position: [f32; 3],
    nodes: [(usize, Option<NodeData>); 4],
}

fn random(limit: u64) -> u64 {
    getrandom::u64().unwrap_or_default() % limit
}

fn pause(now: u64) -> Phase {
    Phase::Waiting(now + 3000 + random(7000))
}

fn distance([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> f32 {
    (a - x).hypot(b - y).hypot(c - z)
}

fn on_foot(entity: &Entity) -> bool {
    entity.tree.health.current > 0 && entity.tree.player_sync.vehicle.is_none()
}

fn stands(entity: &Entity) -> bool {
    let flags = &entity.tree.flags;
    on_foot(entity) && flags.visible && !flags.ragdoll && flags.attachment_target.is_none()
}

fn view_direction([pitch, _, yaw]: [f32; 3]) -> [f32; 3] {
    let pitch = if pitch.abs() > FRAC_PI_4 {
        pitch - FRAC_PI_2
    } else {
        pitch
    };
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    [-sin_yaw * cos_pitch, cos_yaw * cos_pitch, sin_pitch]
}

pub(super) fn degrees_off(rotation: [f32; 3], origin: [f32; 3], body: [f32; 3]) -> f32 {
    let view = view_direction(rotation);
    [-0.8, -0.4, 0.0, 0.4, 0.8]
        .into_iter()
        .map(|height| {
            let point = [body[0], body[1], body[2] + height];
            let along: f32 = (0..3).map(|i| view[i] * (point[i] - origin[i])).sum();
            (along / distance(point, origin).max(0.01))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees()
        })
        .fold(f32::INFINITY, f32::min)
}

fn looks_at(rotation: [f32; 3], origin: [f32; 3], body: [f32; 3]) -> bool {
    let size = BODY_RADIUS.atan2(distance(origin, body)).to_degrees();
    degrees_off(rotation, origin, body) <= size.max(MIN_LOOK_ANGLE)
}

pub(super) fn concealed(
    map: MapView,
    recipient: &Recipient,
    target: [f32; 3],
    reach: f32,
    padding: f32,
    now: u64,
) -> bool {
    let (Some(focus), Some(camera)) = (recipient.focus, recipient.fog_origin(map)) else {
        return false;
    };
    let eye @ [x, y, z] = eye_position(focus);
    if map.player_visible(camera, eye, target, true) {
        return false;
    }
    let around = (0..8).filter_map(|step| {
        let (sin, cos) = (step as f32 * FRAC_PI_4).sin_cos();
        [reach, reach / 2.0]
            .map(|length| [x + cos * length, y + sin * length, z])
            .into_iter()
            .find(|&point| map.clear_segment(eye, point))
    });
    let raised = [x, y, z + 1.0];
    let observers: Vec<_> = [camera, eye]
        .into_iter()
        .chain(recipient.fog_cameras.into_iter().flatten())
        .chain(recipient.fog_turned)
        .chain(recipient.fog_ahead(map, now))
        .chain(around)
        .chain(map.clear_segment(eye, raised).then_some(raised))
        .collect();
    let [dx, dy] = [target[0] - x, target[1] - y];
    let scale = (padding + EXTRA_MARGIN) / dx.hypot(dy).max(0.01);
    let bodies: Vec<_> = [0.0, -scale, scale]
        .map(|side| [target[0] + dy * side, target[1] - dx * side, target[2]])
        .into_iter()
        .filter(|&body| body == target || map.clear_segment(target, body))
        .collect();
    !observers.iter().any(|&from| {
        bodies
            .iter()
            .any(|&body| map.target_visible(from, body, None))
    })
}

impl Spot {
    fn at(position @ [x, y, z]: [f32; 3]) -> Self {
        let (east, x) = sector_axis(x, 512.0, 54.0);
        let (north, y) = sector_axis(y, 512.0, 54.0);
        let (level, z) = sector_axis(z + 1700.0, 0.0, 69.0);
        let [x, y, z] = [x, y, z].map(|ratio| (12, offset(ratio, 12)));
        Self {
            position,
            nodes: [
                (DYNAMIC_STATE, None),
                (ORIENTATION, Some(node(&[(16, 0)]))),
                (SECTOR, Some(node(&[(10, east), (10, north), (6, level)]))),
                (SECTOR_OFFSET, Some(node(&[(1, 0), x, y, z]))),
            ],
        }
    }

    fn of(entity: &Entity) -> Option<Self> {
        let tree = &entity.tree;
        let position = tree.decoded_position(PLAYER_TYPE)?;
        let mut offsets = tree.sector_offset(SECTOR_OFFSET, true)?;
        let mut output = BitOutput::default();
        output.write(1, 0);
        output.copy_from(&mut offsets, 3 * 12)?;
        let offset = NodeData {
            bits: output.bytes,
            len: output.offset,
        };
        let copy = |index: usize| (index, tree.nodes[index].clone());
        Some(Self {
            position,
            nodes: [
                copy(DYNAMIC_STATE),
                copy(ORIENTATION),
                copy(SECTOR),
                (SECTOR_OFFSET, Some(offset)),
            ],
        })
    }
}

impl Decoy {
    fn dress(&self, template: &Entity, spot: &Spot, now: u64) -> Entity {
        let mut tree = SyncTree {
            extended_ids: template.tree.extended_ids,
            ..SyncTree::empty(&PLAYER_TREE)
        };
        for index in KEPT_NODES {
            tree.nodes[index] = template.tree.nodes[index].clone();
        }
        for (index, node) in spot.nodes.clone() {
            tree.nodes[index] = node;
        }
        tree.nodes[TASKS] = Some(NodeData {
            bits: vec![0; 2],
            len: 9,
        });
        Entity {
            owner: self.id,
            owner_frame: None,
            previous_owner: None,
            entity_type: PLAYER_TYPE,
            uniqifier: self.uniqifier,
            token: 0,
            timestamp: now as u32,
            revision: 1,
            node_revisions: Some(vec![1; tree.nodes.len()].into()),
            awaiting_owner: false,
            last_received: now,
            server_slot: false,
            motion: None,
            tree,
        }
    }
}

impl Replication {
    pub(in crate::server::onesync) fn decoy_of(&self, suspect: u16) -> Option<u16> {
        self.decoys.get(&suspect).map(|test| test.id)
    }

    pub(in crate::server::onesync) fn run_decoys(&mut self, now: u64, objects: &Mutex<ObjectIds>) {
        let Some(world) = self.script_world.clone() else {
            return;
        };
        let support = if !self.big {
            DecoySupport::NoOneSync
        } else if !self.settings.fog_of_war || self.collision.is_none() {
            DecoySupport::NoMap
        } else {
            DecoySupport::Ready
        };
        for order in world.decoy_orders(support) {
            let suspect = order.player;
            let present = self.players.contains_key(&suspect);
            let mut test = match self.decoys.remove(&suspect) {
                Some(test) => test,
                None => {
                    let floating = order.place.is_some_and(|place| self.lacks_ground(place));
                    if floating {
                        crate::console::error!(
                            "SetPlayerDecoy: There is no ground under this place. Use the position of a standing player, for example from GetEntityCoords."
                        );
                    }
                    let object = (present && !order.stopped && !floating)
                        .then(|| {
                            let mut objects = objects.lock().expect("OneSync object ID lock");
                            objects.reserve_server(|id| self.id_is_pending(id))
                        })
                        .flatten();
                    let Some(object) = object else {
                        world.finish_decoy(suspect, false);
                        continue;
                    };
                    Decoy {
                        id: order.decoy,
                        object,
                        entity: None,
                        phase: pause(now),
                        spots: BTreeMap::new(),
                        fixed: order.place.map(Spot::at),
                        name: self.unused_name(),
                        uniqifier: random(u64::from(u16::MAX)) as u16,
                        ends: now + u64::from(order.minutes) * 60_000,
                        bucket: self.player_bucket(suspect).unwrap_or_default(),
                        seen: BTreeMap::new(),
                        sampled: 0,
                        stepped: now,
                    }
                }
            };
            if order.stopped || !present || now >= test.ends {
                self.hide_decoy(suspect, &mut test);
                self.retired_server_ids.insert(test.object);
                world.finish_decoy(suspect, !order.stopped && present);
                continue;
            }
            let round = self.step_decoy(suspect, &mut test, &world.shared(), now);
            if let Some((real, looked)) = round {
                world.update_decoy(suspect, |report| report.record(real, looked));
            }
            if let Phase::Waiting(until) = test.phase
                && now >= until
                && round.is_none()
            {
                let lead = world.update_decoy(suspect, |report| {
                    i64::from(report.rounds) - i64::from(report.control_rounds)
                });
                let real = match lead {
                    Some(..=-2) => true,
                    Some(2..) => false,
                    _ => random(2) == 0,
                };
                if !self.start_round(suspect, &mut test, &world.shared(), real, now) {
                    test.phase = Phase::Waiting(now + SEARCH_MILLIS);
                }
            }
            test.stepped = now;
            self.decoys.insert(suspect, test);
        }
    }

    fn lacks_ground(&self, place @ [x, y, z]: [f32; 3]) -> bool {
        self.collision
            .as_ref()
            .map(CollisionMap::view)
            .filter(MapView::is_complete)
            .is_some_and(|map| map.clear_segment(place, [x, y, z - FLOOR_DEPTH]))
    }

    fn unused_name(&self) -> Arc<str> {
        loop {
            let name = NAMES[random(NAMES.len() as u64) as usize];
            let name = format!("{name}{}", 10 + random(9990));
            if !self
                .names
                .values()
                .any(|known| known.eq_ignore_ascii_case(&name))
            {
                return name.into();
            }
        }
    }

    fn hide_decoy(&mut self, suspect: u16, test: &mut Decoy) {
        let Some(entity) = test.entity.take() else {
            return;
        };
        if let Some(player) = self.players.get_mut(&suspect)
            && player.leave_scope(test.object, test.id, &self.names)
        {
            player.queue_removal(test.object, entity.uniqifier, None);
        }
        self.names.remove(&test.id);
    }

    fn testable(&self, test: &Decoy, recipient: &Recipient) -> Option<MapView<'_>> {
        let map = self
            .collision
            .as_ref()
            .filter(|_| self.settings.fog_of_war)
            .map(CollisionMap::view)
            .filter(MapView::is_complete)?;
        let ped = self.entities.get(&self.player_entity_id(recipient.id)?)?;
        let focus = recipient.focus?;
        let near = recipient
            .camera_position
            .is_none_or(|camera| distance(camera, focus) <= CAMERA_REACH);
        (recipient.bucket == test.bucket
            && recipient.vehicle.is_none()
            && recipient.settled
            && on_foot(ped)
            && near)
            .then_some(map)
    }

    fn step_decoy(
        &mut self,
        suspect: u16,
        test: &mut Decoy,
        world: &World,
        now: u64,
    ) -> Option<(bool, bool)> {
        let recipient = self.recipient(suspect, Some(world), now);
        let map = self.testable(test, &recipient);
        if test.fixed.is_none()
            && let Some(map) = map
            && now.saturating_sub(test.sampled) >= SAMPLE_MILLIS
        {
            self.record_spots(test, &recipient, world, map);
            test.sampled = now;
        }
        if recipient.bucket != test.bucket {
            test.bucket = recipient.bucket;
            test.spots.clear();
            test.seen.clear();
        }
        let Phase::Round(round) = &mut test.phase else {
            return None;
        };
        let holds = recipient.focus.zip(map).is_some_and(|(focus, map)| {
            (TOO_NEAR..=TOO_FAR).contains(&distance(focus, round.place))
                && concealed(
                    map,
                    &recipient,
                    round.place,
                    HOLD_REACH,
                    self.settings.fog_padding,
                    now,
                )
        });
        let missing = round.real
            && now.saturating_sub(round.started) > DELIVERY_MILLIS
            && !self.players[&suspect].visible.contains_key(&test.object);
        let over = now >= round.ends;
        if !holds || missing || over {
            let outcome = (round.real, round.gaze >= LOOK_MILLIS);
            test.phase = pause(now);
            self.hide_decoy(suspect, test);
            return (holds && !missing).then_some(outcome);
        }
        if let Some((rotation, origin)) = self.gaze(&recipient, now)
            && looks_at(rotation, origin, round.place)
        {
            round.gaze += now.saturating_sub(test.stepped).min(LONGEST_STEP_MILLIS);
        }
        if let Some(entity) = &mut test.entity
            && now.saturating_sub(round.refreshed) >= REFRESH_MILLIS
        {
            round.refreshed = now;
            entity.timestamp = now as u32;
            entity.revision += 1;
            if let Some(nodes) = &mut entity.node_revisions {
                nodes[SECTOR_OFFSET] = entity.revision;
            }
        }
        None
    }

    fn gaze(&self, recipient: &Recipient, now: u64) -> Option<([f32; 3], [f32; 3])> {
        let ped = self.entities.get(&self.player_entity_id(recipient.id)?)?;
        if now.saturating_sub(ped.last_received) > FRESH_MILLIS {
            return None;
        }
        let origin = recipient.fog_cameras.into_iter().flatten().next();
        Some((
            ped.tree.camera()?.rotation,
            origin.or_else(|| recipient.focus.map(eye_position))?,
        ))
    }

    fn standing_players<'a>(
        &'a self,
        bucket: i32,
        world: &'a World,
    ) -> impl Iterator<Item = (u16, &'a Entity)> {
        self.players.iter().filter_map(move |(&id, player)| {
            let entity = self.entities.get(&player.entity_id?)?;
            (world.player_bucket(id) == Some(bucket) && !world.player_hidden(id) && stands(entity))
                .then_some((id, entity))
        })
    }

    fn record_spots(&self, test: &mut Decoy, recipient: &Recipient, world: &World, map: MapView) {
        let Some(focus) = recipient.focus else {
            return;
        };
        let mut seen = BTreeMap::new();
        for (id, entity) in self.standing_players(test.bucket, world) {
            let Some(position @ [x, y, z]) = entity.tree.decoded_position(PLAYER_TYPE) else {
                continue;
            };
            seen.insert(id, position);
            let walked = test.seen.get(&id).is_some_and(|before| {
                (before[2] - z).abs() < 0.3 && distance(*before, position) < SPOT_SIZE
            });
            let cell = position.map(|value| (value / SPOT_SIZE).floor() as i32);
            if !walked
                || distance(position, focus) > SPOT_RANGE
                || test.spots.contains_key(&cell)
                || map.clear_segment(position, [x, y, z - FLOOR_DEPTH])
            {
                continue;
            }
            let Some(spot) = Spot::of(entity) else {
                continue;
            };
            if test.spots.len() >= MAX_SPOTS {
                let farthest = test
                    .spots
                    .iter()
                    .max_by(|(_, a), (_, b)| {
                        distance(a.position, focus).total_cmp(&distance(b.position, focus))
                    })
                    .map(|(&cell, _)| cell);
                farthest.and_then(|cell| test.spots.remove(&cell));
            }
            test.spots.insert(cell, spot);
        }
        test.seen = seen;
    }

    fn start_round(
        &mut self,
        suspect: u16,
        test: &mut Decoy,
        world: &World,
        real: bool,
        now: u64,
    ) -> bool {
        let recipient = self.recipient(suspect, Some(world), now);
        let Some(spot) = self.choose_spot(test, &recipient, now) else {
            return false;
        };
        let player = &self.players[&suspect];
        if player.has_pending_removal(test.object)
            || (!player.assigned_slots & usable_slots(false)).count_ones() < 2
        {
            return false;
        }
        let templates: Vec<_> = self.standing_players(test.bucket, world).collect();
        let others = templates.iter().filter(|(id, _)| *id != suspect).count();
        let pick = random(others.max(1) as u64) as usize;
        let template = templates
            .iter()
            .filter(|(id, _)| others == 0 || *id != suspect)
            .nth(pick);
        let Some((_, template)) = template else {
            return false;
        };
        if real {
            test.uniqifier = test.uniqifier.wrapping_add(1).max(1);
            test.entity = Some(test.dress(template, &spot, now));
            self.names.insert(test.id, Arc::clone(&test.name));
        }
        test.phase = Phase::Round(Round {
            place: spot.position,
            real,
            started: now,
            ends: now + 12_000 + random(8000),
            gaze: 0,
            refreshed: now,
        });
        true
    }

    fn choose_spot(&self, test: &Decoy, recipient: &Recipient, now: u64) -> Option<Spot> {
        let map = self.testable(test, recipient)?;
        let focus = recipient.focus?;
        let (rotation, origin) = self.gaze(recipient, now)?;
        let mut spots: Vec<_> = test
            .spots
            .values()
            .chain(&test.fixed)
            .filter(|spot| {
                (NEAREST..=FARTHEST).contains(&distance(focus, spot.position))
                    && degrees_off(rotation, origin, spot.position) >= MIN_OFF_VIEW
            })
            .collect();
        for _ in 0..PLACES_PER_SEARCH.min(spots.len()) {
            let spot = spots.swap_remove(random(spots.len() as u64) as usize);
            let crowded = self.players.keys().any(|&id| {
                self.focus(id, self.trusted_vehicle(id))
                    .is_some_and(|other| distance(other, spot.position) < PLAYER_GAP)
            });
            if !crowded
                && concealed(
                    map,
                    recipient,
                    spot.position,
                    CHOOSE_REACH,
                    self.settings.fog_padding,
                    now,
                )
            {
                return Some(spot.clone());
            }
        }
        None
    }
}
