use std::{
    collections::{BTreeMap, VecDeque},
    f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU},
    sync::{Arc, Mutex, atomic::Ordering},
};

use serde::{Deserialize, Serialize};

use super::{
    Entity, NodeData, PLAYER_TREE, PLAYER_TYPE, Recipient, Replication, STREAM_IN_DISTANCE,
    STREAM_OUT_DISTANCE, SyncTree, World,
    bits::BitOutput,
    codec::id_width,
    collision::{CollisionMap, MapView},
    control::ObjectIds,
    frames::usable_slots,
    ped_state,
    scope::eye_position,
    server_spawns::{node, offset, sector_axis},
};
use crate::server::onesync::world::{
    DecoyAction, DecoyAnim, DecoyBehavior, DecoyChange, DecoyPose, DecoySupport, in_world,
};

mod brain;
mod learning;
mod looks;
mod motion;
mod poses;
mod random_tests;
mod rolls;

use brain::{Brain, walkable};
pub(super) use learning::Learner;
use looks::Look;
pub(super) use random_tests::RandomTests;

const STEP_MILLIS: u64 = 100;
const AHEAD_MILLIS: u64 = 1000;
const PLANNED_MILLIS: u64 = 1900;
const DIRECTED_MILLIS: u64 = 300;
const SEARCH_MILLIS: u64 = 1000;
const DELIVERY_MILLIS: u64 = 1000;
const FRESH_MILLIS: u64 = 300;
const LONGEST_STEP_MILLIS: u64 = 100;
const LOOK_MILLIS: u64 = 400;
const COUNTED_MILLIS: u64 = 3000;
const CHECK_MILLIS: u64 = 100;
const MAP_CHANGE_MILLIS: u64 = 30_000;
const IDLE_TEST_MILLIS: u64 = 120_000;
const MAX_LATENCY: u64 = 300;
const FASTEST_SUSPECT: f32 = 9.0;
const CAMERA_SPARE: f32 = 1.0;
const SETTLED_MILLIS: u64 = 500;
const GROUND_DEPTH: f32 = 4.0;
const SPOTS_PER_SEARCH: usize = 8;
const SCOUTED_STEPS: usize = 45;
const SCOUT_CHECKS: usize = 3;
const SCOUT_TURNS: usize = 4;
const HALF_TURN: i32 = 63;
const NEAREST: f32 = 15.0;
const FARTHEST: f32 = 60.0;
const TOO_NEAR: f32 = 5.0;
const TOO_FAR: f32 = 150.0;
const RANDOM_ROUND_MILLIS: u64 = 25_000;
const PLAYER_GAP: f32 = 5.0;
const PREFIRE_ANGLE: f32 = 6.0;
const PREFIRE_EDGE_ANGLE: f32 = 4.0;
const CAMERA_REACH: f32 = 8.0;
const FLOOR_DEPTH: f32 = 1.6;
const EXTRA_MARGIN: f32 = 1.5;
const CHOOSE_REACH: f32 = 4.5;
const HOLD_REACH: f32 = 3.0;
const MIN_OFF_VIEW: f32 = 20.0;
const MIN_LOOK_ANGLE: f32 = 2.0;
const BODY_RADIUS: f32 = 0.4;
const CLEARANCE: f32 = 0.5;
const BODY_HEIGHTS: [f32; 4] = [-0.95, -0.35, 0.25, 0.85];
const KEPT_NODES: [usize; 12] = [0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
const DYNAMIC_STATE: usize = 2;
const GAME_STATE: usize = 4;
const MOTION_GROUP: usize = 10;
const APPEARANCE: usize = 12;
const ORIENTATION: usize = 17;
const MOVEMENT: usize = 18;
const TASKS: usize = 19;
const TASK_DATA: usize = 20;
const SECTOR: usize = 28;
const SECTOR_OFFSET: usize = 29;
const CAMERA: usize = 30;
const VIEW_BITS: usize = 23;
const NAMES: [&str; 8] = [
    "Alex", "Sam", "Max", "Robin", "Charlie", "Toni", "Kim", "Jamie",
];

pub(super) struct Decoy {
    pub(super) id: u16,
    pub(super) object: u16,
    pub(super) entity: Option<Entity>,
    pub(super) phase: Phase,
    pub(super) ends: u64,
    home: Option<[f32; 3]>,
    behavior: DecoyBehavior,
    warned: Vec<&'static str>,
    changes: Vec<(DecoyChange, Option<NodeData>)>,
    overlay: Option<(u64, DecoyAnim)>,
    overlays: usize,
    answer: Option<bool>,
    room: Option<NodeData>,
    planned: Option<Planned>,
    scout: Option<[f32; 3]>,
    fired: bool,
    prefire: Option<f32>,
    aimed: u64,
    shots: u32,
    random: bool,
    counted: u64,
    checked: u64,
    name: Arc<str>,
    uniqifier: u16,
    bucket: i32,
    stepped: u64,
}

struct Planned {
    place: [f32; 3],
    room: Option<NodeData>,
    since: u64,
}

pub(super) enum Phase {
    Waiting(u64),
    Round(Box<Round>),
}

pub(super) struct Round {
    pub(super) place: [f32; 3],
    pub(super) real: bool,
    pub(super) started: u64,
    pub(super) ends: u64,
    pub(super) gaze: u64,
    prefired: bool,
    refreshed: u64,
    steps: VecDeque<Step>,
    brain: Brain,
}

#[derive(Clone, Copy)]
pub(in crate::server::onesync) struct Outcome {
    pub(in crate::server::onesync) real: bool,
    pub(in crate::server::onesync) looked: bool,
    pub(in crate::server::onesync) prefired: bool,
}

struct Step {
    at: u64,
    position: [f32; 3],
    heading: f32,
    nodes: Vec<(usize, Option<NodeData>)>,
    edge: Option<[f32; 3]>,
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

fn heading_of(entity: &Entity) -> Option<f32> {
    let turn = entity.tree.nodes[ORIENTATION]
        .as_ref()?
        .reader()
        .read_signed(8)?;
    Some(wrap_angle(turn as f32 / 127.0 * TAU))
}

fn random(limit: u64) -> u64 {
    getrandom::u64().unwrap_or_default() % limit
}

fn random_part() -> f32 {
    random(1001) as f32 / 1000.0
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

fn has_room(map: MapView, [x, y, z]: [f32; 3]) -> bool {
    [-0.4, 0.4].into_iter().all(|height| {
        let center = [x, y, z + height];
        (0..8).all(|step| {
            let (sin, cos) = (step as f32 * FRAC_PI_4).sin_cos();
            map.world_clear(
                center,
                [x + cos * CLEARANCE, y + sin * CLEARANCE, z + height],
            )
        })
    })
}

fn scout(
    map: MapView,
    focus: [f32; 3],
    reached: &mut Option<[f32; 3]>,
    suits: impl Fn([f32; 3]) -> bool,
) -> Option<[f32; 3]> {
    let near = |place: [f32; 3]| distance(focus, place) <= FARTHEST;
    let mut place = reached.take().filter(|&place| near(place)).unwrap_or(focus);
    let mut heading = random_part() * TAU;
    for step in 1..=SCOUTED_STEPS {
        let next = (0..SCOUT_TURNS).find_map(|_| {
            let (sin, cos) = heading.sin_cos();
            let [x, y] = [place[0] + cos, place[1] + sin];
            let next = walkable(map, place, [x, y])
                .map(|z| [x, y, z])
                .filter(|&next| near(next));
            if next.is_none() {
                heading = random_part() * TAU;
            }
            next
        });
        place = next?;
        if step % SCOUT_CHECKS == 0 && suits(place) {
            *reached = Some(place);
            return *reached;
        }
    }
    *reached = Some(place);
    None
}

pub(super) fn concealed(
    map: MapView,
    recipient: &Recipient,
    target: [f32; 3],
    reach: Option<f32>,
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
    let mut observers: Vec<_> = [camera, eye]
        .into_iter()
        .chain(recipient.fog_cameras.into_iter().flatten())
        .chain(recipient.fog_turned)
        .chain(recipient.fog_ahead(map, now))
        .collect();
    if let Some(reach) = reach {
        let camera_reach = recipient
            .fog_cameras
            .into_iter()
            .flatten()
            .fold(reach, |longest: f32, camera| {
                longest.max(distance(camera, eye) + CAMERA_SPARE)
            });
        let orbit = [
            (0.0_f32, 8, reach.max(camera_reach)),
            (35.0, 8, camera_reach),
            (65.0, 4, camera_reach),
            (90.0, 1, camera_reach),
        ];
        observers.extend(orbit.into_iter().flat_map(|(pitch, count, length)| {
            let (rise, flat) = pitch.to_radians().sin_cos();
            (0..count).filter_map(move |step| {
                let (sin, cos) = (step as f32 / count as f32 * TAU).sin_cos();
                [length, length / 2.0]
                    .map(|length| {
                        let flat = flat * length;
                        [x + cos * flat, y + sin * flat, z + rise * length]
                    })
                    .into_iter()
                    .find(|&point| map.world_clear(eye, point))
            })
        }));
    }
    let [dx, dy] = [target[0] - x, target[1] - y];
    let length = dx.hypot(dy).max(0.01);
    let beside = |side: f32, height: f32| {
        [
            target[0] + dy / length * side,
            target[1] - dx / length * side,
            target[2] + height,
        ]
    };
    let mut points: Vec<_> = BODY_HEIGHTS
        .into_iter()
        .flat_map(|height| [beside(-BODY_RADIUS, height), beside(BODY_RADIUS, height)])
        .collect();
    points.extend(BODY_HEIGHTS.map(|height| {
        [
            target[0] - dx / length * BODY_RADIUS,
            target[1] - dy / length * BODY_RADIUS,
            target[2] + height,
        ]
    }));
    if reach.is_some() {
        let margin = padding + EXTRA_MARGIN;
        points.extend(
            [-margin, margin]
                .into_iter()
                .filter(|&side| map.world_clear(target, beside(side, 0.0)))
                .flat_map(|side| BODY_HEIGHTS.map(|height| beside(side, height))),
        );
    }
    observers
        .into_iter()
        .all(|from| map.world_hides(from, points.iter().copied()))
        && map.is_complete()
}

impl Step {
    fn at(position @ [x, y, z]: [f32; 3], turned: f32, at: u64) -> Self {
        let (east, x) = sector_axis(x, 512.0, 54.0);
        let (north, y) = sector_axis(y, 512.0, 54.0);
        let (level, z) = sector_axis(z + 1700.0, 0.0, 69.0);
        let [x, y, z] = [x, y, z].map(|ratio| (12, offset(ratio, 12)));
        let turn = (wrap_angle(turned) / TAU * 127.0).round() as i32;
        let heading = [
            (1, usize::from(turn < 0)),
            (7, turn.abs().min(HALF_TURN) as usize),
        ];
        Self {
            at,
            position,
            heading: turned,
            nodes: vec![
                (ORIENTATION, Some(node(&[heading, heading].concat()))),
                (SECTOR, Some(node(&[(10, east), (10, north), (6, level)]))),
                (SECTOR_OFFSET, Some(node(&[(1, 0), x, y, z, (2, 0)]))),
            ],
            edge: None,
        }
    }

    fn waiting_at(mut self, edge: Option<[f32; 3]>) -> Self {
        self.edge = edge;
        self
    }

    fn with(mut self, index: usize, node: Option<NodeData>) -> Self {
        self.nodes.push((index, node));
        self
    }
}

impl Round {
    fn refresh(&mut self, entity: &mut Entity, now: u64) {
        if now.saturating_sub(self.refreshed) < STEP_MILLIS {
            return;
        }
        self.refreshed = now;
        entity.timestamp = now as u32;
        entity.revision += 1;
        let revisions = entity.node_revisions.as_deref_mut().unwrap_or_default();
        let nodes = &self.step(now).nodes;
        let restarted = nodes
            .iter()
            .any(|(index, node)| *index == TASKS && *node != entity.tree.nodes[TASKS]);
        if restarted && let Some(revision) = revisions.get_mut(GAME_STATE) {
            *revision = entity.revision;
        }
        for (index, node) in nodes {
            let data = restarted && (TASK_DATA..SECTOR).contains(index);
            let known = &mut entity.tree.nodes[*index];
            if node.is_some() && (*index == SECTOR_OFFSET || data || known != node) {
                known.clone_from(node);
                if let Some(revision) = revisions.get_mut(*index) {
                    *revision = entity.revision;
                }
            }
        }
    }

    fn step(&self, now: u64) -> &Step {
        let next = self.steps.partition_point(|step| step.at <= now);
        &self.steps[next.max(1) - 1]
    }

    fn forget_past(&mut self, now: u64) {
        while self.steps.get(1).is_some_and(|step| step.at <= now) {
            self.steps.pop_front();
        }
    }

    fn stop(&mut self, now: u64, stand: impl Fn(&mut Brain) -> Vec<Step>) {
        self.forget_past(now);
        self.steps.truncate(1);
        self.brain.stop_at(&self.steps[0], now);
        self.steps.extend(stand(&mut self.brain));
    }

    fn outcome(&self) -> Outcome {
        Outcome {
            real: self.real,
            looked: self.gaze >= LOOK_MILLIS,
            prefired: self.prefired,
        }
    }
}

impl Decoy {
    fn dress(&self, template: &Entity, first: &Step, now: u64) -> Entity {
        let mut tree = SyncTree {
            extended_ids: template.tree.extended_ids,
            ..SyncTree::empty(&PLAYER_TREE)
        };
        for index in KEPT_NODES {
            tree.nodes[index] = template.tree.nodes[index].clone();
        }
        tree.nodes[CAMERA] = template.tree.nodes[CAMERA]
            .clone()
            .filter(|node| node.reader().read(3) == Some(0) && node.len >= VIEW_BITS);
        for (index, node) in first.nodes.clone() {
            tree.nodes[index] = node;
        }
        tree.nodes[TASKS] = Some(rolls::no_task());
        for (change, look) in &self.changes {
            if let Some(node) = changed(&tree, change, look.as_ref()) {
                tree.nodes[change_index(change)] = Some(node);
            }
        }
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

fn changed(tree: &SyncTree, change: &DecoyChange, look: Option<&NodeData>) -> Option<NodeData> {
    let wear = |dress: &dyn Fn(&mut Look)| {
        let mut look = Look::read(tree.nodes[APPEARANCE].as_ref()?)?;
        dress(&mut look);
        Some(look.write())
    };
    match change {
        DecoyChange::Weapon(weapon) => {
            ped_state::with_weapon(tree.nodes[GAME_STATE].as_ref()?, weapon)
        }
        DecoyChange::Stealth(stealth) => ped_state::with_stealth(
            tree.nodes[GAME_STATE].as_ref()?,
            id_width(tree.extended_ids),
            *stealth,
        ),
        DecoyChange::Look(_) => look.cloned(),
        DecoyChange::Model(model) => Some(Look::of_model(*model).write()),
        DecoyChange::Clothes {
            slot,
            drawable,
            texture,
            collection,
        } => wear(&|look| look.wear(*slot, *drawable, *texture, *collection)),
        DecoyChange::Prop {
            slot,
            prop,
            collection,
        } => wear(&|look| look.put_on(*slot, *prop, *collection)),
    }
}

fn change_index(change: &DecoyChange) -> usize {
    match change {
        DecoyChange::Weapon(_) | DecoyChange::Stealth(_) => GAME_STATE,
        _ => APPEARANCE,
    }
}

fn replaces(new: &DecoyChange, old: &DecoyChange) -> bool {
    match (new, old) {
        (DecoyChange::Look(_) | DecoyChange::Model(_), old) => change_index(old) == APPEARANCE,
        (DecoyChange::Weapon(_), DecoyChange::Weapon(_))
        | (DecoyChange::Stealth(_), DecoyChange::Stealth(_)) => true,
        (DecoyChange::Clothes { slot, .. }, DecoyChange::Clothes { slot: known, .. })
        | (DecoyChange::Prop { slot, .. }, DecoyChange::Prop { slot: known, .. }) => slot == known,
        _ => false,
    }
}

fn replace_node(entity: &mut Entity, index: usize, node: NodeData) {
    if entity.tree.nodes[index].as_ref() == Some(&node) {
        return;
    }
    entity.tree.nodes[index] = Some(node);
    entity.revision += 1;
    let revision = entity.revision;
    if let Some(known) = entity
        .node_revisions
        .as_deref_mut()
        .and_then(|revisions| revisions.get_mut(index))
    {
        *known = revision;
    }
}

impl Decoy {
    fn show_overlay(&mut self) {
        let Some(entity) = &mut self.entity else {
            return;
        };
        let look = entity.tree.nodes[APPEARANCE].as_ref().and_then(Look::read);
        if let Some(mut look) = look {
            let anim = self.overlay.as_ref().map(|(_, anim)| anim);
            look.play(anim.map(|anim| (anim, self.overlays)));
            replace_node(entity, APPEARANCE, look.write());
        }
    }
}

impl Replication {
    fn change_decoy(&self, test: &mut Decoy, action: DecoyAction, now: u64) -> Option<DecoyAction> {
        match action {
            DecoyAction::Change(change) => {
                let look = match change {
                    DecoyChange::Look(player) => self.look_of(player),
                    _ => None,
                };
                let node = match &test.entity {
                    Some(entity) => changed(&entity.tree, &change, look.as_ref()),
                    None => look.clone(),
                };
                let possible = match change {
                    DecoyChange::Look(_) => look.is_some(),
                    _ => test.entity.is_none() || node.is_some(),
                };
                test.answer = Some(possible);
                if possible {
                    if let Some((entity, node)) = test.entity.as_mut().zip(node) {
                        replace_node(entity, change_index(&change), node);
                    }
                    test.changes.retain(|(old, _)| !replaces(&change, old));
                    test.changes.push((change, look));
                    test.show_overlay();
                }
                None
            }
            DecoyAction::Pose(DecoyPose::Anim(anim), millis) if anim.secondary() => {
                let ends = millis.map_or(u64::MAX, |millis| now + u64::from(millis));
                test.overlay = Some((ends, anim));
                test.overlays += 1;
                test.show_overlay();
                test.answer = Some(true);
                None
            }
            DecoyAction::Stop => {
                test.overlay = None;
                test.show_overlay();
                Some(DecoyAction::Stop)
            }
            action => Some(action),
        }
    }

    fn look_of(&self, player: u16) -> Option<NodeData> {
        let ped = self.entities.get(&self.player_entity_id(player)?)?;
        let mut look = Look::read(ped.tree.nodes[APPEARANCE].as_ref()?)?;
        look.play(None);
        Some(look.write())
    }

    pub(in crate::server::onesync) fn decoy_of(&self, suspect: u16) -> Option<u16> {
        self.decoys.get(&suspect).map(|test| test.id)
    }

    pub(in crate::server::onesync) fn decoy_distance(&self, suspect: u16) -> Option<f32> {
        let test = self.decoys.get(&suspect)?;
        let place = test.entity.as_ref()?.tree.decoded_position(PLAYER_TYPE)?;
        Some(distance(self.focus(suspect, None)?, place))
    }

    pub(in crate::server::onesync) fn report_shot(&mut self, suspect: u16) {
        if let Some(test) = self.decoys.get_mut(&suspect) {
            test.fired = true;
        }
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
        if std::mem::take(&mut self.maps_changed) || self.maps_loading.load(Ordering::Acquire) {
            self.decoys_pause = now + MAP_CHANGE_MILLIS;
        }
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
                        phase: match order.place {
                            Some(_) => Phase::Waiting(now),
                            None => pause(now),
                        },
                        home: order.place,
                        behavior: order.behavior,
                        warned: Vec::new(),
                        changes: Vec::new(),
                        overlay: None,
                        overlays: 0,
                        answer: None,
                        room: order.place.and_then(|place| self.room_at(place)),
                        planned: None,
                        scout: None,
                        fired: false,
                        prefire: None,
                        aimed: 0,
                        shots: 0,
                        random: order.random,
                        counted: now,
                        checked: 0,
                        name: self.unused_name(),
                        uniqifier: random(u64::from(u16::MAX)) as u16,
                        ends: now + u64::from(order.millis),
                        bucket: self.player_bucket(suspect).unwrap_or_default(),
                        stepped: now,
                    }
                }
            };
            let idle = test.random && now.saturating_sub(test.counted) > IDLE_TEST_MILLIS;
            if order.stopped || !present || idle || now >= test.ends {
                self.hide_decoy(suspect, &mut test);
                self.retired_server_ids.insert(test.object);
                if world.finish_decoy(suspect, !order.stopped && present) {
                    self.learner.exclude(suspect);
                }
                continue;
            }
            let finished = self.step_decoy(suspect, &mut test, &world.shared(), now);
            let shown = test.entity.as_ref();
            let shown = shown.and_then(|entity| entity.tree.decoded_position(PLAYER_TYPE));
            let answer = test.answer.take();
            let free = answer.is_none()
                && matches!(&test.phase, Phase::Round(round) if !round.brain.busy());
            if let Some(action) = world.exchange_decoy(suspect, shown, answer, free)
                && let Some(action) = self.change_decoy(&mut test, action, now)
                && let Phase::Round(round) = &mut test.phase
            {
                round.brain.asked = Some(action);
            }
            if test.overlay.as_ref().is_some_and(|(ends, _)| now >= *ends) {
                test.overlay = None;
                test.show_overlay();
            }
            if let Some(distance) = test.prefire.take() {
                world.tell_decoy_shot(suspect, distance, false);
            }
            if test.home.is_some() {
                if matches!(test.phase, Phase::Round(_)) {
                    world.update_decoy(suspect, |report| report.placed(test.aimed, test.shots));
                }
            } else if let Some(outcome) = finished {
                test.counted = now;
                world.update_decoy(suspect, |report| report.record(outcome));
            }
            if let Phase::Waiting(until) = test.phase
                && now >= until
                && finished.is_none()
            {
                let lead = world.update_decoy(suspect, |report| {
                    i64::from(report.rounds) - i64::from(report.control_rounds)
                });
                let real = match lead {
                    _ if test.home.is_some() => true,
                    Some(..=-2) => true,
                    Some(2..) => false,
                    _ => random(2) == 0,
                };
                if !self.start_round(suspect, &mut test, &world.shared(), real, now) {
                    let wait = if test.planned.is_some() {
                        CHECK_MILLIS
                    } else {
                        SEARCH_MILLIS
                    };
                    test.phase = Phase::Waiting(now + wait);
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

    fn testable(
        &self,
        test: &Decoy,
        recipient: &Recipient,
        world: &World,
        now: u64,
    ) -> Option<MapView<'_>> {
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
            && near
            && now >= self.decoys_pause
            && self
                .own_camera_distance(recipient.id)
                .is_some_and(|length| length <= CAMERA_REACH)
            && self.players[&recipient.id].latency <= MAX_LATENCY
            && recipient
                .motion
                .is_none_or(|motion| motion.speed() <= FASTEST_SUSPECT)
            && !world.script_bypasses_fog(recipient.id)
            && !map.clear_segment(focus, [focus[0], focus[1], focus[2] - GROUND_DEPTH]))
        .then_some(map)
    }

    fn stage(
        &self,
        test: &Decoy,
        recipient: &Recipient,
        place: [f32; 3],
        reach: f32,
    ) -> Option<MapView<'_>> {
        let near = recipient
            .focus
            .is_some_and(|focus| distance(focus, place) <= reach);
        self.collision
            .as_ref()
            .filter(|_| self.settings.fog_of_war && recipient.bucket == test.bucket && near)
            .map(CollisionMap::view)
            .filter(MapView::is_complete)
    }

    fn room_at(&self, place: [f32; 3]) -> Option<NodeData> {
        self.entities
            .values()
            .filter(|entity| entity.entity_type == PLAYER_TYPE)
            .find(|entity| {
                let position = entity.tree.decoded_position(PLAYER_TYPE);
                position.is_some_and(|position| distance(position, place) < PLAYER_GAP)
            })
            .and_then(|entity| entity.tree.nodes[DYNAMIC_STATE].clone())
    }

    fn step_decoy(
        &mut self,
        suspect: u16,
        test: &mut Decoy,
        world: &World,
        now: u64,
    ) -> Option<Outcome> {
        let recipient = self.recipient(suspect, Some(world), now);
        let testable = self.testable(test, &recipient, world, now);
        let placed = test.home.is_some();
        let stays = test.behavior.stays_when_seen;
        let fired = std::mem::take(&mut test.fired);
        if !placed {
            test.bucket = recipient.bucket;
        }
        let map = match &test.phase {
            Phase::Round(round) if stays => {
                self.stage(test, &recipient, round.place, STREAM_OUT_DISTANCE)
            }
            _ => testable,
        };
        let Phase::Round(round) = &mut test.phase else {
            return None;
        };
        if let Some(map) = map
            && round.brain.wants_to_think(now)
        {
            let steps = self.think(&mut round.brain, map, &recipient, now);
            round.steps.extend(steps);
        }
        if let Some(action) = round.brain.unknown.take()
            && !test.warned.contains(&action.name())
        {
            test.warned.push(action.name());
            crate::console::error!(
                "The decoy cannot do {} yet, so it returned false. It learns it when players on foot do it. Put \"set sv_decoyLearning true\" in server.cfg, so it learns all the time and remembers it.",
                action.name()
            );
        }
        round.forget_past(now);
        round.place = round.step(now).position;
        let reach =
            (!stays && now.saturating_sub(test.checked) >= CHECK_MILLIS).then_some(HOLD_REACH);
        if reach.is_some() {
            test.checked = now;
        }
        let hidden = |place| {
            testable.is_some_and(|map| self.stays_hidden(map, &recipient, place, reach, now))
        };
        let is_hidden = hidden(round.place);
        let holds = if stays { map.is_some() } else { is_hidden };
        let leads_out = !stays
            && [AHEAD_MILLIS / 2, AHEAD_MILLIS]
                .map(|ahead| round.step(now + ahead).position)
                .into_iter()
                .any(|place| place != round.place && !hidden(place));
        if holds && leads_out {
            round.stop(now, |brain| self.rest(brain));
        }
        if test.answer.is_none() {
            test.answer = round.brain.answer(now);
        }
        let missing = round.real
            && now.saturating_sub(round.started) > DELIVERY_MILLIS
            && !self.players[&suspect].visible.contains_key(&test.object);
        if !holds || missing || now >= round.ends {
            let outcome = round.outcome();
            if round.brain.busy() {
                test.answer = Some(false);
            }
            let counts = !missing && now.saturating_sub(round.started) >= COUNTED_MILLIS;
            test.phase = if placed {
                Phase::Waiting(now + SEARCH_MILLIS)
            } else {
                pause(now)
            };
            self.hide_decoy(suspect, test);
            return counts.then_some(outcome);
        }
        if is_hidden && let Some((rotation, origin)) = self.gaze(&recipient, now) {
            if looks_at(rotation, origin, round.place) {
                let looked = now.saturating_sub(test.stepped).min(LONGEST_STEP_MILLIS);
                round.gaze += looked;
                test.aimed += looked;
            }
            let waits_for_peek = round
                .step(now)
                .edge
                .is_some_and(|edge| degrees_off(rotation, origin, edge) <= PREFIRE_EDGE_ANGLE);
            if fired
                && (waits_for_peek || degrees_off(rotation, origin, round.place) <= PREFIRE_ANGLE)
            {
                round.prefired = true;
                test.shots += 1;
                test.prefire = round.real.then(|| distance(origin, round.place));
            }
        }
        if let Some(entity) = &mut test.entity {
            round.refresh(entity, now);
        }
        None
    }

    fn stays_hidden(
        &self,
        map: MapView,
        recipient: &Recipient,
        place: [f32; 3],
        reach: Option<f32>,
        now: u64,
    ) -> bool {
        recipient
            .focus
            .is_some_and(|focus| (TOO_NEAR..=TOO_FAR).contains(&distance(focus, place)))
            && concealed(map, recipient, place, reach, self.settings.fog_padding, now)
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
        let Some(planned) = test.planned.take() else {
            test.planned = self
                .choose_spot(test, &recipient, world, now)
                .map(|(place, room)| Planned {
                    place,
                    room,
                    since: now,
                });
            return false;
        };
        let placed = test.home.is_some();
        let fits = if test.behavior.stays_when_seen {
            self.stage(test, &recipient, planned.place, STREAM_IN_DISTANCE)
                .is_some()
        } else {
            self.testable(test, &recipient, world, now)
                .is_some_and(|map| {
                    let reach = Some(if placed { HOLD_REACH } else { CHOOSE_REACH });
                    self.stays_hidden(map, &recipient, planned.place, reach, now)
                })
        };
        if !fits {
            return false;
        }
        if now.saturating_sub(planned.since) < SETTLED_MILLIS {
            test.planned = Some(planned);
            return false;
        }
        let Planned { place, room, .. } = planned;
        let mut brain = Brain::new(place, test.home, test.behavior, room.clone(), now);
        let first = Step::at(place, brain.heading(), now).with(DYNAMIC_STATE, room);
        let Some(entity) = self.disguise(suspect, test, &first, world, now) else {
            return false;
        };
        brain.view = entity.tree.nodes[CAMERA].clone();
        brain.motion = entity.tree.nodes[MOTION_GROUP].clone();
        if real {
            self.show_decoy(test, entity);
            test.show_overlay();
        }
        test.phase = Phase::Round(Box::new(Round {
            place,
            real,
            started: now,
            ends: if placed {
                test.ends
            } else if test.random {
                now + RANDOM_ROUND_MILLIS
            } else {
                now + 12_000 + random(8000)
            },
            gaze: 0,
            prefired: false,
            refreshed: now,
            steps: VecDeque::from([first]),
            brain,
        }));
        true
    }

    fn choose_spot(
        &self,
        test: &mut Decoy,
        recipient: &Recipient,
        world: &World,
        now: u64,
    ) -> Option<([f32; 3], Option<NodeData>)> {
        if let Some(home) = test.home.filter(|_| test.behavior.stays_when_seen) {
            return self
                .stage(test, recipient, home, STREAM_IN_DISTANCE)
                .map(|_| (home, test.room.clone()));
        }
        let map = self.testable(test, recipient, world, now)?;
        if let Some(home) = test.home {
            return self
                .stays_hidden(map, recipient, home, Some(HOLD_REACH), now)
                .then(|| (home, test.room.clone()));
        }
        let focus = recipient.focus?;
        let (rotation, origin) = self.gaze(recipient, now)?;
        let suits = |place: [f32; 3]| {
            (NEAREST..=FARTHEST).contains(&distance(focus, place))
                && degrees_off(rotation, origin, place) >= MIN_OFF_VIEW
        };
        let free = |place: [f32; 3]| {
            let crowded = self.players.keys().any(|&id| {
                self.focus(id, self.trusted_vehicle(id))
                    .is_some_and(|other| distance(other, place) < PLAYER_GAP)
            });
            !crowded
                && has_room(map, place)
                && concealed(
                    map,
                    recipient,
                    place,
                    Some(CHOOSE_REACH),
                    self.settings.fog_padding,
                    now,
                )
        };
        let mut spots: Vec<_> = self
            .learner
            .spots
            .values()
            .filter(|spot| suits(spot.position))
            .collect();
        for _ in 0..SPOTS_PER_SEARCH.min(spots.len()) {
            let spot = spots.swap_remove(random(spots.len() as u64) as usize);
            if free(spot.position) {
                return Some((spot.position, spot.room.clone()));
            }
        }
        let suits = |place| suits(place) && free(place);
        scout(map, focus, &mut test.scout, suits).map(|place| (place, None))
    }
}
