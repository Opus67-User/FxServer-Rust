use std::{
    collections::{BTreeMap, VecDeque},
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

const STEP_MILLIS: u64 = 100;
const AHEAD_MILLIS: u64 = 1000;
const TRACK_MILLIS: u64 = 20_000;
const TRACK_STEPS: usize = (TRACK_MILLIS / STEP_MILLIS) as usize;
const CHECKED_STEPS: usize = 20;
const SEARCH_MILLIS: u64 = 1000;
const DELIVERY_MILLIS: u64 = 1000;
const FRESH_MILLIS: u64 = 300;
const LONGEST_STEP_MILLIS: u64 = 100;
const LOOK_MILLIS: u64 = 400;
const MAX_TRACKS: usize = 64;
const TRACKS_PER_SEARCH: usize = 8;
const CELL_SIZE: f32 = 4.0;
const RECORDING_RANGE: f32 = 150.0;
const LONGEST_STEP: f32 = 2.0;
const HIGHEST_STEP: f32 = 0.3;
const HALF_TURN: i32 = 63;
const LARGEST_TURN: u64 = 30;
const NEAREST: f32 = 15.0;
const FARTHEST: f32 = 60.0;
const TOO_NEAR: f32 = 10.0;
const TOO_FAR: f32 = 90.0;
const PLAYER_GAP: f32 = 5.0;
const PLACED_RANGE: f32 = 300.0;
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
const MOVEMENT: usize = 18;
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
    pub(super) tracks: BTreeMap<[i32; 3], Track>,
    trails: BTreeMap<u16, VecDeque<Arc<Step>>>,
    fixed: bool,
    name: Arc<str>,
    uniqifier: u16,
    pub(super) ends: u64,
    bucket: i32,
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
    track: Track,
}

type Track = Arc<[Arc<Step>]>;

pub(super) struct Step {
    at: u64,
    pub(super) position: [f32; 3],
    nodes: [(usize, Option<NodeData>); 5],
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

impl Step {
    fn at(position @ [x, y, z]: [f32; 3], turn: i32, at: u64) -> Self {
        let (east, x) = sector_axis(x, 512.0, 54.0);
        let (north, y) = sector_axis(y, 512.0, 54.0);
        let (level, z) = sector_axis(z + 1700.0, 0.0, 69.0);
        let [x, y, z] = [x, y, z].map(|ratio| (12, offset(ratio, 12)));
        let heading = [
            (1, usize::from(turn < 0)),
            (7, turn.unsigned_abs() as usize),
        ];
        Self {
            at,
            position,
            nodes: [
                (DYNAMIC_STATE, None),
                (ORIENTATION, Some(node(&[heading, heading].concat()))),
                (MOVEMENT, None),
                (SECTOR, Some(node(&[(10, east), (10, north), (6, level)]))),
                (SECTOR_OFFSET, Some(node(&[(1, 0), x, y, z]))),
            ],
        }
    }

    fn of(entity: &Entity, at: u64) -> Option<Self> {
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
            at,
            position,
            nodes: [
                copy(DYNAMIC_STATE),
                copy(ORIENTATION),
                copy(MOVEMENT),
                copy(SECTOR),
                (SECTOR_OFFSET, Some(offset)),
            ],
        })
    }

    fn follows(&self, before: &Self) -> bool {
        self.at.saturating_sub(before.at) < 5 * STEP_MILLIS
            && (self.position[2] - before.position[2]).abs() < HIGHEST_STEP
            && distance(self.position, before.position) < LONGEST_STEP
    }
}

fn standing_track(place: [f32; 3], millis: u64) -> Track {
    let mut turn = random(2 * HALF_TURN as u64 + 1) as i32 - HALF_TURN;
    let mut at = 0;
    let mut steps = Vec::new();
    while at < millis {
        steps.push(Arc::new(Step::at(place, turn, at)));
        at += 2000 + random(4000);
        turn += random(2 * LARGEST_TURN + 1) as i32 - LARGEST_TURN as i32;
        turn = (turn + HALF_TURN).rem_euclid(2 * HALF_TURN + 1) - HALF_TURN;
    }
    steps.into()
}

impl Round {
    fn standing(place: [f32; 3], millis: u64, now: u64) -> Self {
        Self {
            place,
            real: true,
            started: now,
            ends: now + millis,
            gaze: 0,
            refreshed: now,
            track: standing_track(place, millis),
        }
    }

    fn refresh(&mut self, entity: &mut Entity, now: u64) {
        if now.saturating_sub(self.refreshed) < STEP_MILLIS {
            return;
        }
        self.refreshed = now;
        entity.timestamp = now as u32;
        entity.revision += 1;
        let revisions = entity.node_revisions.as_deref_mut().unwrap_or_default();
        for (index, node) in &self.step(now).nodes {
            let known = &mut entity.tree.nodes[*index];
            if node.is_some() && (*index == SECTOR_OFFSET || known != node) {
                known.clone_from(node);
                if let Some(revision) = revisions.get_mut(*index) {
                    *revision = entity.revision;
                }
            }
        }
    }

    fn step(&self, now: u64) -> &Arc<Step> {
        let elapsed = now.saturating_sub(self.started);
        let next = self
            .track
            .partition_point(|step| step.at - self.track[0].at <= elapsed);
        &self.track[next.max(1) - 1]
    }
}

impl Decoy {
    fn keep_track(&mut self, trail: &VecDeque<Arc<Step>>, focus: [f32; 3]) {
        let cell = trail[0]
            .position
            .map(|value| (value / CELL_SIZE).floor() as i32);
        if self.tracks.contains_key(&cell) {
            return;
        }
        if self.tracks.len() >= MAX_TRACKS {
            let farthest = self
                .tracks
                .iter()
                .max_by(|(_, a), (_, b)| {
                    distance(a[0].position, focus).total_cmp(&distance(b[0].position, focus))
                })
                .map(|(&cell, _)| cell);
            farthest.and_then(|cell| self.tracks.remove(&cell));
        }
        self.tracks.insert(cell, trail.iter().cloned().collect());
    }

    fn dress(&self, template: &Entity, first: &Step, now: u64) -> Entity {
        let mut tree = SyncTree {
            extended_ids: template.tree.extended_ids,
            ..SyncTree::empty(&PLAYER_TREE)
        };
        for index in KEPT_NODES {
            tree.nodes[index] = template.tree.nodes[index].clone();
        }
        for (index, node) in first.nodes.clone() {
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
                    let object = (present && !order.stopped)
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
                        phase: order.place.map_or_else(
                            || pause(now),
                            |place| {
                                Phase::Round(Round::standing(place, u64::from(order.millis), now))
                            },
                        ),
                        tracks: BTreeMap::new(),
                        trails: BTreeMap::new(),
                        fixed: order.place.is_some(),
                        name: self.unused_name(),
                        uniqifier: random(u64::from(u16::MAX)) as u16,
                        ends: now + u64::from(order.millis),
                        bucket: self.player_bucket(suspect).unwrap_or_default(),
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
            if test.fixed {
                if let Some(looked) = self.step_placed(suspect, &mut test, &world.shared(), now) {
                    world.update_decoy(suspect, |report| {
                        report.rounds = 1;
                        report.looked = u32::from(looked);
                    });
                }
                test.stepped = now;
                self.decoys.insert(suspect, test);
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

    fn step_placed(
        &mut self,
        suspect: u16,
        test: &mut Decoy,
        world: &World,
        now: u64,
    ) -> Option<bool> {
        let recipient = self.recipient(suspect, Some(world), now);
        let Phase::Round(round) = &test.phase else {
            return None;
        };
        let place = round.place;
        let in_range = recipient.bucket == test.bucket
            && recipient
                .focus
                .is_some_and(|focus| distance(focus, place) <= PLACED_RANGE);
        if !in_range {
            self.hide_decoy(suspect, test);
        } else if test.entity.is_none() {
            let step = Arc::clone(round.step(now));
            let mut entity = self.disguise(suspect, test, &step, world, now)?;
            entity.tree.nodes[DYNAMIC_STATE] = self
                .standing_players(test.bucket, world)
                .find(|(_, player)| {
                    let position = player.tree.decoded_position(PLAYER_TYPE);
                    position.is_some_and(|position| distance(position, place) < PLAYER_GAP)
                })
                .and_then(|(_, player)| player.tree.nodes[DYNAMIC_STATE].clone());
            self.show_decoy(test, entity);
        }
        let through_wall = test.entity.is_some()
            && self
                .gaze(&recipient, now)
                .is_some_and(|(rotation, origin)| looks_at(rotation, origin, place))
            && self.testable(test, &recipient).is_some_and(|map| {
                let padding = self.settings.fog_padding;
                concealed(map, &recipient, place, HOLD_REACH, padding, now)
            });
        let Phase::Round(round) = &mut test.phase else {
            return None;
        };
        if through_wall {
            round.gaze += now.saturating_sub(test.stepped).min(LONGEST_STEP_MILLIS);
        }
        round.refresh(test.entity.as_mut()?, now);
        Some(round.gaze >= LOOK_MILLIS)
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
        if let Some(map) = map
            && now.saturating_sub(test.sampled) >= STEP_MILLIS
        {
            self.record_tracks(test, &recipient, world, map, now);
            test.sampled = now;
        }
        if recipient.bucket != test.bucket {
            test.bucket = recipient.bucket;
            test.tracks.clear();
            test.trails.clear();
        }
        let Phase::Round(round) = &mut test.phase else {
            return None;
        };
        round.place = round.step(now).position;
        let ahead = round.step(now + AHEAD_MILLIS).position;
        let holds = map.is_some_and(|map| {
            self.stays_hidden(map, &recipient, round.place, now)
                && (ahead == round.place || self.stays_hidden(map, &recipient, ahead, now))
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
        if let Some(entity) = &mut test.entity {
            round.refresh(entity, now);
        }
        None
    }

    fn stays_hidden(&self, map: MapView, recipient: &Recipient, place: [f32; 3], now: u64) -> bool {
        recipient
            .focus
            .is_some_and(|focus| (TOO_NEAR..=TOO_FAR).contains(&distance(focus, place)))
            && concealed(
                map,
                recipient,
                place,
                HOLD_REACH,
                self.settings.fog_padding,
                now,
            )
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

    fn record_tracks(
        &self,
        test: &mut Decoy,
        recipient: &Recipient,
        world: &World,
        map: MapView,
        now: u64,
    ) {
        let Some(focus) = recipient.focus else {
            return;
        };
        let mut trails = BTreeMap::new();
        for (id, entity) in self.standing_players(test.bucket, world) {
            let Some(step) = Step::of(entity, now) else {
                continue;
            };
            let [x, y, z] = step.position;
            if distance(step.position, focus) > RECORDING_RANGE
                || map.clear_segment(step.position, [x, y, z - FLOOR_DEPTH])
            {
                continue;
            }
            let mut trail = test.trails.remove(&id).unwrap_or_default();
            if trail.back().is_some_and(|before| !step.follows(before)) {
                trail.clear();
            }
            trail.push_back(Arc::new(step));
            if trail.len() > TRACK_STEPS {
                trail.pop_front();
            }
            if trail.len() == TRACK_STEPS {
                test.keep_track(&trail, focus);
            }
            trails.insert(id, trail);
        }
        test.trails = trails;
    }

    fn disguise(
        &self,
        suspect: u16,
        test: &Decoy,
        first: &Step,
        world: &World,
        now: u64,
    ) -> Option<Entity> {
        let player = &self.players[&suspect];
        if player.has_pending_removal(test.object)
            || (!player.assigned_slots & usable_slots(false)).count_ones() < 2
        {
            return None;
        }
        let templates: Vec<_> = self.standing_players(test.bucket, world).collect();
        let others = templates.iter().filter(|(id, _)| *id != suspect).count();
        let pick = random(others.max(1) as u64) as usize;
        let (_, template) = templates
            .iter()
            .filter(|(id, _)| others == 0 || *id != suspect)
            .nth(pick)?;
        Some(test.dress(template, first, now))
    }

    fn show_decoy(&mut self, test: &mut Decoy, mut entity: Entity) {
        test.uniqifier = test.uniqifier.wrapping_add(1).max(1);
        entity.uniqifier = test.uniqifier;
        test.entity = Some(entity);
        self.names.insert(test.id, Arc::clone(&test.name));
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
        let Some(track) = self.choose_track(test, &recipient, now) else {
            return false;
        };
        let Some(entity) = self.disguise(suspect, test, &track[0], world, now) else {
            return false;
        };
        if real {
            self.show_decoy(test, entity);
        }
        test.phase = Phase::Round(Round {
            place: track[0].position,
            real,
            started: now,
            ends: now + 12_000 + random(8000),
            gaze: 0,
            refreshed: now,
            track,
        });
        true
    }

    fn choose_track(&self, test: &Decoy, recipient: &Recipient, now: u64) -> Option<Track> {
        let map = self.testable(test, recipient)?;
        let focus = recipient.focus?;
        let (rotation, origin) = self.gaze(recipient, now)?;
        let mut tracks: Vec<_> = test
            .tracks
            .values()
            .filter(|track| {
                let start = track[0].position;
                (NEAREST..=FARTHEST).contains(&distance(focus, start))
                    && degrees_off(rotation, origin, start) >= MIN_OFF_VIEW
            })
            .cloned()
            .collect();
        for _ in 0..TRACKS_PER_SEARCH.min(tracks.len()) {
            let track = tracks.swap_remove(random(tracks.len() as u64) as usize);
            let start = track[0].position;
            let crowded = self.players.keys().any(|&id| {
                self.focus(id, self.trusted_vehicle(id))
                    .is_some_and(|other| distance(other, start) < PLAYER_GAP)
            });
            if !crowded
                && concealed(
                    map,
                    recipient,
                    start,
                    CHOOSE_REACH,
                    self.settings.fog_padding,
                    now,
                )
                && track
                    .iter()
                    .step_by(CHECKED_STEPS)
                    .chain(track.last())
                    .all(|step| self.stays_hidden(map, recipient, step.position, now))
            {
                return Some(track);
            }
        }
        None
    }
}
