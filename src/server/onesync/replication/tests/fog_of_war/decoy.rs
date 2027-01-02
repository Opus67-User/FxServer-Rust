use std::{
    collections::BTreeSet,
    f32::consts::{PI, TAU},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::*;
use crate::server::onesync::{
    control::{ObjectIds, REQUEST_OBJECT_IDS},
    replication::{
        Outcome,
        decoy::{Phase, Round, concealed, degrees_off},
    },
    world::{DecoyAction, DecoyAnim, DecoyBehavior, DecoyPose, DecoyReport, DecoySupport},
};

const SUSPECT: u16 = 1;
const DECOY: u16 = 900;
const HIDDEN: [f32; 3] = [50.0, 0.0, 94.0];
const START: u64 = 1_000_000;
const ROLL_SPEED: f32 = 0.5;
const AWAY: [f32; 3] = [140.0, 0.0, 94.0];
const CORNER: [f32; 2] = [27.0, 60.0];
const GAITS: [(f32, f32, f32); 10] = [
    (0.15, 0.0, 0.0),
    (0.45, 0.0, 0.0),
    (0.45, 0.0, 0.12),
    (0.0, 0.0, 0.0),
    (0.0, 0.15, 0.0),
    (0.15, 0.0, -0.12),
    (0.0, 0.0, 0.2),
    (0.0, -0.15, 0.0),
    (-0.12, 0.0, 0.0),
    (0.3, 0.1, -0.05),
];

type SavedMoment = ([f32; 2], f32, f32, f32, Option<NodeData>);
type SavedRoll = (f32, u8, Vec<SavedMoment>, Vec<Option<NodeData>>);
type Saved = (
    u32,
    u16,
    Vec<Vec<SavedMoment>>,
    Vec<[f32; 3]>,
    Vec<SavedRoll>,
);

struct Scene {
    sync: Replication,
    world: ScriptWorld,
    objects: Mutex<ObjectIds>,
    now: u64,
    root: tempfile::TempDir,
    camera: [f32; 3],
}

fn bits(fields: &[(usize, usize)]) -> NodeData {
    let mut output = BitOutput::default();
    for &(width, value) in fields {
        output.write(width, value);
    }
    NodeData {
        bits: output.bytes,
        len: output.offset,
    }
}

fn roll_data() -> NodeData {
    bits(&[(32, 0xabcd_1234), (11, 77)])
}

fn camera(yaw: f32) -> NodeData {
    let angle = |radians: f32| (radians / TAU * 511.0).round() as i32;
    let signed = |value: i32| (usize::from(value < 0) << 9) | value.unsigned_abs() as usize;
    bits(&[
        (3, 0),
        (10, signed(angle(std::f32::consts::FRAC_PI_2))),
        (10, signed(angle(yaw))),
    ])
}

fn map() -> tempfile::TempDir {
    let corners = [
        [-300.0, -300.0, 93.0],
        [300.0, -300.0, 93.0],
        [300.0, 300.0, 93.0],
        [-300.0, 300.0, 93.0],
    ];
    let mut records = panel(27.0, 60.0, 130.0, 1, 0);
    for triangle in [[0, 1, 2], [2, 3, 0]] {
        records.extend([1, 0, 0, 0]);
        for value in triangle
            .into_iter()
            .flat_map(|corner: usize| corners[corner])
        {
            records.extend(f32::to_le_bytes(value));
        }
    }
    profile(&records)
}

fn heading(radians: f32) -> NodeData {
    let turn = (((radians + PI).rem_euclid(TAU) - PI) / TAU * 127.0).round() as i32;
    let half = [
        (1, usize::from(turn < 0)),
        (7, turn.unsigned_abs() as usize),
    ];
    bits(&[half, half].concat())
}

fn yaw_to([x, y]: [f32; 2], [to_x, to_y]: [f32; 2]) -> f32 {
    (x - to_x).atan2(to_y - y)
}

fn gap_to_view(from: [f32; 3], place: [f32; 3]) -> f32 {
    let [dx, dy] = [CORNER[0] - from[0], CORNER[1] - from[1]];
    let [px, py] = [place[0] - from[0], place[1] - from[1]];
    (dy * px - dx * py) / dx.hypot(dy)
}

impl Scene {
    fn new() -> Self {
        Self::with_players(3)
    }

    fn with_players(count: u16) -> Self {
        let root = map();
        let (mut sync, world) = big_world(count);
        sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
        sync.settings.fog_of_war = true;
        for id in 1..=count {
            let tree = &mut sync.entities.get_mut(&id).unwrap().tree;
            tree.nodes[3] = Some(bits(&[(1, 1), (4, 0)]));
            tree.nodes[8] = Some(bits(&[(1, 0)]));
            tree.nodes[9] = Some(ped_health(Some(200), 200, 0));
            tree.nodes[12] = Some(bits(&[(32, 7000 + usize::from(id))]));
            tree.nodes[17] = Some(bits(&[(16, 0x1111 * usize::from(id))]));
            tree.nodes[18] = Some(bits(&[(9, 77)]));
            tree.nodes[20] = Some(bits(&[(9, 88)]));
            tree.nodes[30] = Some(camera(PI));
        }
        let mut objects = ObjectIds::default();
        objects.grant(SUSPECT, REQUEST_OBJECT_IDS, |_| false);
        let mut scene = Self {
            sync,
            world,
            objects: Mutex::new(objects),
            now: START,
            root,
            camera: [0.0, 0.0, 0.65],
        };
        scene.tick(&[(1, [0.0, 0.0, 94.0]), (2, HIDDEN), (3, [0.0, 9.0, 94.0])]);
        scene
    }

    fn tick(&mut self, positions: &[(u16, [f32; 3])]) {
        self.advance(20, positions);
    }

    fn advance(&mut self, millis: u64, positions: &[(u16, [f32; 3])]) {
        self.now += millis;
        let [x, y, z] = self.camera;
        let payload = rmp_serde::to_vec(&(-1, x, y, z)).unwrap();
        self.sync.report_camera(SUSPECT, &payload);
        for &(id, position) in positions {
            self.sync
                .handle_clones(id, vec![position_at(id, position)], |_| true, self.now);
        }
        for entity in self.sync.entities.values_mut() {
            entity.last_received = self.now;
        }
        self.sync.follow_players(self.now);
        let root = self.root.path().to_path_buf();
        self.sync.learn(self.now, || (root, 3889));
        self.sync.run_decoys(self.now, &self.objects);
    }

    fn run(&mut self, millis: u64) {
        for _ in 0..millis / 20 {
            self.tick(&[]);
            self.frame(SUSPECT);
        }
    }

    fn stand_at(&mut self, place: [f32; 3]) {
        for _ in 0..100 {
            self.advance(100, &[(2, place)]);
            self.wait();
        }
        self.advance(100, &[(2, AWAY)]);
        self.wait();
        self.run(400);
    }

    fn teach(&mut self) {
        self.sync.settings.decoy_learning = true;
        for (area, [from_x, from_y]) in [
            [45.0, 0.0],
            [50.0, 85.0],
            [42.0, 45.0],
            [50.0, -45.0],
            [60.0, 25.0],
            [10.0, -30.0],
        ]
        .into_iter()
        .enumerate()
        {
            let [mut x, mut y, mut turned] = [from_x, from_y, area as f32];
            for step in 0..200 {
                let gait = (step / 10 + area) % GAITS.len();
                let (front, side, turn) = GAITS[gait];
                turned += turn;
                let (sin, cos) = turned.sin_cos();
                x += side * cos - front * sin;
                y += side * sin + front * cos;
                let tree = &mut self.sync.entities.get_mut(&2).unwrap().tree;
                tree.nodes[17] = Some(heading(turned));
                tree.nodes[18] = Some(bits(&[(9, gait)]));
                tree.nodes[30] = Some(camera((turned + PI).rem_euclid(TAU) - PI));
                self.advance(100, &[(2, [x, y, 94.0])]);
            }
        }
        self.sync.settings.decoy_learning = false;
        self.advance(100, &[(2, AWAY)]);
    }

    fn teach_rolls(&mut self, headings: &[f32]) {
        self.sync.settings.decoy_learning = true;
        for &turned in headings {
            let [mut x, mut y] = [45.0, 0.0];
            for step in 0..16 {
                let rolling = (4..12).contains(&step);
                let tree = &mut self.sync.entities.get_mut(&2).unwrap().tree;
                tree.nodes[17] = Some(heading(turned));
                tree.nodes[19] = Some(if rolling {
                    x -= ROLL_SPEED * turned.sin();
                    y += ROLL_SPEED * turned.cos();
                    let script = [(1, 1), (32, 0x1234), (3, 2), (8, 0b10_0100)];
                    let roll = [(10, 3), (7, 0x55), (5, 9)];
                    let aim = [(10, 4), (7, 1), (5, 3)];
                    bits(&[&script[..], &roll, &aim].concat())
                } else {
                    bits(&[(9, 0)])
                });
                tree.nodes[22] = rolling.then(roll_data);
                self.advance(100, &[(2, [x, y, 94.0])]);
            }
            self.advance(1000, &[(2, AWAY)]);
        }
        self.sync.settings.decoy_learning = false;
    }

    fn wait(&mut self) {
        if let Some(test) = self.sync.decoys.get_mut(&SUSPECT) {
            test.phase = Phase::Waiting(u64::MAX);
        }
    }

    fn try_round(&mut self, real: bool) -> bool {
        let before = self.report();
        self.world
            .update_decoy(SUSPECT, |report| {
                report.rounds = if real { 0 } else { 2 };
                report.control_rounds = if real { 2 } else { 0 };
            })
            .unwrap();
        for _ in 0..50 {
            self.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(0);
            self.tick(&[]);
            if self.active().is_some() {
                break;
            }
        }
        self.world
            .update_decoy(SUSPECT, |report| *report = before)
            .unwrap();
        self.active().is_some_and(|round| round.real == real)
    }

    fn decoy_place(&self) -> Option<[f32; 3]> {
        let entity = self.sync.decoys.get(&SUSPECT)?.entity.as_ref()?;
        entity.tree.decoded_position(PLAYER_TYPE)
    }

    fn saved(&self) -> PathBuf {
        self.root.path().join("decoy-learning.bin")
    }

    fn aim(&mut self, from: [f32; 3], yaw: f32) {
        let offset = [3.0 * yaw.sin(), -3.0 * yaw.cos(), 1.2];
        self.camera = offset;
        self.look((yaw + PI).rem_euclid(TAU) - PI);
        self.advance(50, &[(SUSPECT, from)]);
        self.frame(SUSPECT);
        self.assert_hidden_from(from, offset);
    }

    fn assert_hidden_from(&self, from: [f32; 3], offset: [f32; 3]) {
        let Some([x, y, z]) = self.decoy_place() else {
            return;
        };
        let map = self.sync.collision.as_ref().unwrap();
        let eye = [from[0], from[1], from[2] + 0.65];
        let camera = std::array::from_fn(|axis| from[axis] + offset[axis]);
        for observer in [eye, camera] {
            for height in [-0.9, -0.45, 0.0, 0.4, 0.75] {
                for side in [
                    [0.0, 0.0],
                    [0.35, 0.0],
                    [-0.35, 0.0],
                    [0.0, 0.35],
                    [0.0, -0.35],
                ] {
                    let point = [x + side[0], y + side[1], z + height];
                    assert!(
                        !map.clear_segment(observer, point),
                        "{observer:?} sees {point:?} at {}",
                        self.now - START
                    );
                }
            }
        }
    }

    fn order(&self, place: Option<[f32; 3]>) {
        self.world
            .start_decoy(
                SUSPECT,
                "Player 1",
                600_000,
                place,
                DecoyBehavior::default(),
                || DECOY,
            )
            .unwrap();
    }

    fn start(&mut self) -> u16 {
        self.order(None);
        self.stand_at(HIDDEN);
        self.sync.decoys[&SUSPECT].object
    }

    fn round(&mut self, real: bool) {
        assert!(self.try_round(real), "round started");
        let round = self.active().unwrap();
        for (axis, expected) in HIDDEN.into_iter().enumerate() {
            assert!((round.place[axis] - expected).abs() < 0.05);
        }
    }

    fn round_at(&self, [x, y, z]: [f32; 3]) -> bool {
        self.active().is_some_and(|round| {
            let [a, b, c] = round.place;
            (x - a).hypot(y - b) < 0.1 && (z - c).abs() < 0.1
        })
    }

    fn active(&self) -> Option<&Round> {
        match &self.sync.decoys.get(&SUSPECT)?.phase {
            Phase::Round(round) => Some(round),
            Phase::Waiting(_) => None,
        }
    }

    fn report(&self) -> DecoyReport {
        self.world
            .update_decoy(SUSPECT, |report| *report)
            .unwrap_or_default()
    }

    fn end_round(&mut self) {
        if self.decoy_place().is_some() {
            self.frame(SUSPECT);
        }
        let now = self.now;
        if let Phase::Round(round) = &mut self.sync.decoys.get_mut(&SUSPECT).unwrap().phase {
            round.ends = now;
            round.started -= 3000;
        }
        self.tick(&[]);
    }

    fn finished(&self) -> Vec<bool> {
        self.world
            .events()
            .into_iter()
            .filter_map(|event| match event {
                WorldEvent::DecoyFinished(result) if result.player == SUSPECT => {
                    Some(result.report.finished)
                }
                _ => None,
            })
            .collect()
    }

    fn look(&mut self, yaw: f32) {
        self.sync.entities.get_mut(&SUSPECT).unwrap().tree.nodes[30] = Some(camera(yaw));
    }

    fn frame(&mut self, id: u16) -> Vec<Sent> {
        sent(&self.sync.frame(id, self.now).unwrap())
    }

    fn slots(&mut self, id: u16) -> Vec<(u16, bool)> {
        self.sync
            .take_slot_events(id)
            .into_iter()
            .map(|event| (event.player, event.entered))
            .collect()
    }
}

#[derive(Debug, PartialEq)]
enum Sent {
    Create(u16, u16, Vec<u8>),
    Sync(u16, Vec<u8>),
    Remove(u16),
}

impl Sent {
    fn object(&self) -> u16 {
        match self {
            Self::Create(object, ..) | Self::Sync(object, _) | Self::Remove(object) => *object,
        }
    }
}

fn sent(packets: &[Vec<u8>]) -> Vec<Sent> {
    let mut records = Vec::new();
    for packet in packets {
        let payload = frame_records(packet);
        let mut reader = BitReader::new(&payload);
        let mut read = |width| reader.read(width).unwrap();
        loop {
            match read(3) {
                kind @ (1 | 2) => {
                    let object = read(13) as u16;
                    let owner = read(16) as u16;
                    if kind == 1 {
                        assert_eq!(read(4), u64::from(PLAYER_TYPE));
                        read(32);
                    }
                    read(16);
                    read(64);
                    read(32);
                    let length = read(12);
                    let payload = (0..length).map(|_| read(8) as u8).collect();
                    records.push(if kind == 1 {
                        Sent::Create(object, owner, payload)
                    } else {
                        Sent::Sync(object, payload)
                    });
                }
                3 => {
                    read(1);
                    records.push(Sent::Remove(read(13) as u16));
                    read(16);
                }
                5 => {
                    read(64);
                }
                _ => break,
            }
        }
    }
    records
}

fn read_create(
    node: &Node,
    reader: &mut Bits<'_>,
    source: &[Option<NodeData>],
    nodes: &mut [Option<NodeData>],
) {
    if node.modes & CREATE == 0
        || node.additional
        || node.gate & CREATE != 0 && reader.read(1).unwrap() == 0
    {
        return;
    }
    match node.kind {
        NodeKind::Group(children) => {
            for child in children {
                read_create(child, reader, source, nodes);
            }
        }
        NodeKind::Data(index) => {
            let len = source[index].as_ref().unwrap().len;
            let mut output = BitOutput::default();
            output.copy_from(reader, len).unwrap();
            nodes[index] = Some(NodeData {
                bits: output.bytes,
                len,
            });
        }
    }
}

#[test]
fn only_the_suspect_receives_the_decoy_and_nothing_else_knows_it() {
    let mut scene = Scene::new();
    let object = scene.start();
    assert!(!scene.sync.entities.contains_key(&object));
    assert!(!scene.objects.lock().unwrap().owns(SUSPECT, object));
    for id in 1..=3 {
        scene.frame(id);
        scene.slots(id);
    }
    scope_events(&scene.world);
    scene.round(true);
    let records = scene.frame(SUSPECT);
    assert_eq!(scene.slots(SUSPECT), [(DECOY, true)]);
    let payload = records
        .iter()
        .find_map(|record| match record {
            Sent::Create(id, DECOY, payload) if *id == object => Some(payload.clone()),
            _ => None,
        })
        .expect("decoy create");
    let source = &scene.sync.decoys[&SUSPECT].entity.as_ref().unwrap().tree;
    let mut tree = SyncTree::empty(&PLAYER_TREE);
    let mut reader = Bits::new(&payload);
    read_create(&PLAYER_TREE, &mut reader, &source.nodes, &mut tree.nodes);
    assert!(reader.remaining() < 8);
    let data = tree.entity_data(PLAYER_TYPE);
    assert!(data.coordinates.has_position);
    for (axis, expected) in HIDDEN.into_iter().enumerate() {
        assert!((data.coordinates.position[axis] - expected).abs() < 0.05);
    }
    assert!([7002, 7003].contains(&data.model));
    assert_eq!(data.health.current, 200);
    assert!(data.flags.visible && !data.flags.ragdoll);
    assert!(data.player_sync.vehicle.is_none());
    let turn = &tree.nodes[17].as_ref().unwrap().bits;
    assert_eq!(turn[0], turn[1]);
    assert_eq!(tree.nodes[19].as_ref().unwrap().len, 9);
    assert!(tree.nodes[20].is_none());

    for id in 2..=3 {
        for _ in 0..3 {
            assert!(
                scene
                    .frame(id)
                    .iter()
                    .all(|record| record.object() != object)
            );
        }
        assert!(scene.slots(id).iter().all(|&(player, _)| player != DECOY));
    }
    assert!(scene.world.entity_for_object(object).is_none());
    assert!(scene.world.player_ped(DECOY).is_none());
    assert!(
        scope_events(&scene.world)
            .iter()
            .all(|&(observer, player, _)| observer != DECOY && player != DECOY)
    );
    let mut updates = 0;
    for _ in 0..50 {
        scene.tick(&[]);
        updates += scene
            .frame(SUSPECT)
            .iter()
            .filter(|record| matches!(record, Sent::Sync(id, _) if *id == object))
            .count();
    }
    assert!((9..=11).contains(&updates), "{updates}");

    scene.end_round();
    assert_eq!(scene.slots(SUSPECT), [(DECOY, false)]);
    assert!(scene.frame(SUSPECT).contains(&Sent::Remove(object)));
    assert!(!scene.sync.names.contains_key(&DECOY));
    assert_eq!((scene.report().rounds, scene.report().looked), (1, 0));
    assert!(scope_events(&scene.world).is_empty());
}

#[test]
fn a_control_round_sends_nothing_and_is_scored_the_same_way() {
    let mut scene = Scene::new();
    let object = scene.start();
    scene.frame(SUSPECT);
    scene.slots(SUSPECT);
    for real in [false, true] {
        for looks in [false, true] {
            scene.look(PI);
            scene.round(real);
            if looks {
                scene.look(-PI / 2.0);
            }
            for _ in 0..30 {
                scene.tick(&[]);
                let records = scene.frame(SUSPECT);
                assert!(real || records.iter().all(|record| record.object() != object));
            }
            assert_eq!(scene.slots(SUSPECT).is_empty(), !real);
            scene.end_round();
            scene.frame(SUSPECT);
            scene.slots(SUSPECT);
            scene.look(PI);
            scene.run(600);
        }
    }
    assert_eq!(
        scene.report(),
        DecoyReport {
            rounds: 2,
            looked: 1,
            control_rounds: 2,
            control_looked: 1,
            ..DecoyReport::default()
        }
    );
    scene.round(true);
    scene.look(-PI / 2.0);
    scene.run(200);
    scene.look(PI);
    scene.end_round();
    assert_eq!((scene.report().rounds, scene.report().looked), (3, 1));
}

#[test]
fn a_round_ends_without_a_result_before_the_decoy_could_come_into_view() {
    type Change = fn(&mut Scene);
    let changes: [(&str, Change); 9] = [
        ("walks around the wall", |scene| {
            for step in 1..=48 {
                scene.tick(&[(SUSPECT, [0.0, 0.14 * 9.0 * step as f32, 94.0])]);
            }
        }),
        ("comes near", |scene| {
            for step in 1..=20 {
                scene.tick(&[(SUSPECT, [0.0, step as f32 * 3.0, 94.0])]);
            }
            scene.tick(&[(SUSPECT, [44.0, 0.0, 94.0])]);
        }),
        ("teleports", |scene| {
            scene.tick(&[(SUSPECT, [-20.0, 0.0, 94.0])]);
        }),
        ("changes bucket", |scene| {
            scene.world.set_player_bucket(SUSPECT, 4);
            scene.tick(&[]);
        }),
        ("fog turned off", |scene| {
            scene.sync.settings.fog_of_war = false;
            scene.tick(&[]);
        }),
        ("dies", |scene| {
            let tree = &mut scene.sync.entities.get_mut(&SUSPECT).unwrap().tree;
            tree.health.current = 0;
            scene.tick(&[]);
        }),
        ("enters a vehicle", |scene| {
            let tree = &mut scene.sync.entities.get_mut(&SUSPECT).unwrap().tree;
            tree.player_sync.vehicle = Some(70);
            scene.tick(&[]);
        }),
        ("uses a free camera", |scene| {
            let tree = &mut scene.sync.entities.get_mut(&SUSPECT).unwrap().tree;
            tree.nodes[30] = Some(bits(&[(2, 2), (57, 0), (20, 0)]));
            scene.tick(&[]);
        }),
        ("wall removed", |scene| {
            let open = profile(&panel(200.0, 5.0, 97.0, 1, 0));
            scene.sync.collision = Some(collision::CollisionMap::load(open.path()).unwrap());
            scene.tick(&[]);
        }),
    ];
    for (name, change) in changes {
        for real in [true, false] {
            let mut scene = Scene::new();
            let object = scene.start();
            scene.round(real);
            scene.frame(SUSPECT);
            scene.slots(SUSPECT);
            change(&mut scene);
            assert!(scene.active().is_none(), "{name}");
            assert_eq!(scene.report(), DecoyReport::default(), "{name}");
            let removed = scene
                .frame(SUSPECT)
                .iter()
                .any(|record| matches!(record, Sent::Remove(id) if *id == object));
            assert_eq!(removed, real, "{name}");
        }
    }
}

#[test]
fn the_decoy_is_gone_while_the_wall_still_covers_it_from_every_nearby_place() {
    let mut scene = Scene::new();
    scene.start();
    scene.round(true);
    for step in 0..600 {
        let y = step as f32 * 0.14;
        scene.tick(&[(SUSPECT, [0.0, y, 94.0])]);
        if scene.active().is_none() {
            break;
        }
        let map = scene.sync.collision.as_ref().unwrap();
        for ahead in [0.0, 1.0, 2.0, 2.9] {
            assert!(!map.visible([0.0, y + ahead, 94.0], HIDDEN), "{y}");
        }
    }
    assert!(scene.active().is_none());
}

#[test]
fn places_need_a_floor_a_wide_wall_and_distance_from_the_view() {
    let mut scene = Scene::new();
    scene.start();
    let map = scene.sync.collision.as_ref().unwrap().view();
    let recipient = scene.sync.recipient(SUSPECT, None, scene.now);
    let hidden = |place, reach| concealed(map, &recipient, place, reach, 1.2, scene.now);
    assert!(hidden(HIDDEN, Some(4.5)));
    assert!(!hidden([20.0, 0.0, 94.0], Some(3.0)));
    let corner = [50.0, 108.0, 94.0];
    assert!(!map.player_visible([0.0, 0.0, 94.65], [0.0, 0.0, 94.65], corner, true));
    assert!(!hidden(corner, Some(3.0)));
    let ahead = [std::f32::consts::FRAC_PI_2, 0.0, 0.0];
    assert!(degrees_off(ahead, [0.0; 3], [0.0, 30.0, 0.0]) < 1.0);
    assert!((degrees_off(ahead, [0.0; 3], [30.0, 0.0, 0.0]) - 90.0).abs() < 1.0);
    assert!(degrees_off([0.0; 3], [0.0; 3], [0.0, 30.0, 0.0]) < 1.0);

    scene.look(-PI / 2.0);
    for _ in 0..20 {
        scene.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(0);
        scene.tick(&[]);
        assert!(!scene.round_at(HIDDEN));
    }
    let mut scene = Scene::new();
    let floating = [50.0, 0.0, 120.0];
    scene.order(None);
    scene.stand_at(floating);
    scene.try_round(true);
    assert!(!scene.round_at(floating));
}

#[test]
fn stopping_and_leaving_clean_up_and_free_the_object_id() {
    for leaves in [false, true] {
        let mut scene = Scene::new();
        let object = scene.start();
        scene.round(true);
        scene.frame(SUSPECT);
        if leaves {
            scene.sync.remove_peer(SUSPECT);
        } else {
            assert!(scene.world.stop_decoy(SUSPECT));
            assert!(!scene.world.stop_decoy(SUSPECT));
        }
        scene.tick(&[]);
        assert!(scene.sync.decoys.is_empty());
        assert!(!scene.sync.names.contains_key(&DECOY));
        assert_eq!(scene.finished(), [false]);
        if !leaves {
            assert!(scene.sync.id_is_pending(object));
            assert!(scene.frame(SUSPECT).contains(&Sent::Remove(object)));
        }
        assert!(scene.sync.retired_server_ids.contains(&object));
    }
    let mut scene = Scene::new();
    scene.start();
    scene.now = scene.sync.decoys[&SUSPECT].ends - 40;
    scene.tick(&[]);
    assert!(scene.finished().is_empty());
    scene.tick(&[]);
    assert_eq!(scene.finished(), [true]);
}

#[test]
fn a_moving_decoy_is_never_visible_and_moves_like_the_learned_players() {
    type Path = fn(f32) -> ([f32; 2], f32);
    let paths: [(&str, Path); 5] = [
        ("along the wall", |time| {
            let y = 45.0 * (time * 0.13).sin();
            ([20.0, y], if (time * 0.13).cos() > 0.0 { 0.0 } else { PI })
        }),
        ("to the corner and back", |time| {
            let part = 0.5 - 0.5 * (time * 0.18).cos();
            let [x, y] = [2.0 + 20.0 * part, 70.0 * part];
            ([x, y], yaw_to([x, y], CORNER))
        }),
        ("circles", |time| {
            let (sin, cos) = (time * 0.5).sin_cos();
            ([5.0 + 10.0 * cos, 10.0 * sin], time * 0.5)
        }),
        ("turns the camera", |time| ([15.0, 40.0], time * 2.0)),
        ("zigzags beside the corner", |time| {
            let y = 48.0 + 8.0 * (time * 0.8).sin();
            ([12.0, y], yaw_to([12.0, y], CORNER) + (time * 1.7).sin())
        }),
    ];
    let mut walked = 0.0;
    for (name, path) in paths {
        let mut scene = Scene::new();
        scene.teach();
        scene.order(None);
        let mut rounds = 0;
        let mut last: Option<[f32; 3]> = None;
        for step in 0..1200 {
            if let Some(test) = scene.sync.decoys.get_mut(&SUSPECT)
                && let Phase::Waiting(until) = &mut test.phase
            {
                *until = (*until).min(scene.now + 500);
            }
            scene
                .world
                .update_decoy(SUSPECT, |report| report.control_rounds = report.rounds + 2)
                .unwrap();
            let ([x, y], yaw) = path(step as f32 * 0.05);
            scene.aim([x, y, 94.0], yaw);
            let place = scene.decoy_place();
            rounds += usize::from(place.is_some() && last.is_none());
            if let (Some([x, y, z]), Some([a, b, c])) = (place, last) {
                let step = (x - a).hypot(y - b);
                assert!(step < 1.0 && (z - c).abs() < 0.1, "{name}: jumped {step} m");
                walked += step;
            }
            last = place;
        }
        assert!(rounds > 0, "{name}");
    }
    assert!(walked > 60.0, "{walked}");
}

#[test]
fn a_moving_decoy_comes_nearer_to_the_edge_of_cover_and_stays_near_its_place() {
    let from = [0.0, 0.0, 94.0];
    let home = [50.0, 91.0, 94.0];
    let mut scene = Scene::new();
    scene.teach();
    scene.order(Some(home));
    let mut nearest = f32::INFINITY;
    let mut shown = 0;
    for _ in 0..2400 {
        scene.aim(from, 0.0);
        if let Some(place) = scene.decoy_place() {
            shown += 1;
            nearest = nearest.min(gap_to_view(from, place));
            let away = (place[0] - home[0]).hypot(place[1] - home[1]);
            assert!(away < 12.5, "{away}");
        }
    }
    assert!(shown > 2000, "{shown}");
    let start = gap_to_view(from, home);
    assert!(nearest < start - 1.0, "{start} -> {nearest}");
}

#[test]
fn a_moving_decoy_never_sticks_through_a_wall() {
    let from = [0.0, 40.0, 94.0];
    let mut nearest = f32::INFINITY;
    for y in [0.0, 30.0, 50.0] {
        let mut scene = Scene::new();
        scene.teach();
        scene.order(Some([28.2, y, 94.0]));
        for _ in 0..4000 {
            scene.advance(50, &[(SUSPECT, from)]);
            scene.frame(SUSPECT);
            if let Some([x, ..]) = scene.decoy_place() {
                nearest = nearest.min(x - CORNER[0]);
            }
        }
    }
    assert!(nearest.is_finite() && nearest > 0.35, "{nearest} m");
}

#[test]
fn a_decoy_finds_places_where_nobody_has_stood() {
    let from = [10.0, 40.0, 94.0];
    let mut scene = Scene::new();
    scene.order(None);
    let started = (0..40).any(|_| {
        scene.tick(&[(SUSPECT, from), (2, AWAY), (3, AWAY)]);
        scene.try_round(true)
    });
    assert!(started);
    let place = scene.decoy_place().unwrap();
    assert!(place[0] > CORNER[0] && (place[2] - 94.0).abs() < 0.2);
    assert!((15.0..=60.5).contains(&(place[0] - from[0]).hypot(place[1] - from[1])));
    scene.assert_hidden_from(from, [0.0, 0.0, 0.65]);
}

#[test]
fn a_decoy_rolls_like_the_learned_players() {
    let headings = [-2.5, -1.5, -0.5, 0.5, 1.5, 2.5];
    let mut scene = Scene::new();
    scene.teach_rolls(&headings);
    scene.order(Some(HIDDEN));
    let (mut rolls, mut rolling, mut sequences) = (0, 0, BTreeSet::new());
    let mut last: Option<[f32; 3]> = None;
    for _ in 0..4000 {
        scene.advance(100, &[]);
        scene.frame(SUSPECT);
        let place = scene.decoy_place();
        let Some(entity) = scene.sync.decoys[&SUSPECT].entity.as_ref() else {
            (last, rolling) = (None, 0);
            continue;
        };
        let nodes = &entity.tree.nodes;
        let mut task = nodes[19].as_ref().unwrap().reader();
        assert_eq!(task.read(1), Some(0));
        let moved = match (place, last) {
            (Some([x, y, _]), Some([a, b, _])) => (x - a).hypot(y - b),
            _ => 0.0,
        };
        if task.read(8) == Some(1) {
            assert_eq!(task.read(10), Some(3));
            assert_eq!(task.read(7), Some(0x55));
            if rolling == 0 {
                sequences.insert(task.read(5).unwrap());
            }
            assert!(nodes[20] == Some(roll_data()));
            let turn = nodes[17].as_ref().unwrap().reader().read_signed(8).unwrap();
            let turned = turn as f32 / 127.0 * TAU;
            assert!(headings.iter().any(|known| (known - turned).abs() < 0.06));
            assert!((moved - ROLL_SPEED).abs() < 0.05, "{moved}");
            rolling += 1;
        } else {
            assert!(moved < 0.05, "{moved}");
            assert!(matches!(rolling, 0 | 8), "{rolling}");
            rolls += usize::from(rolling == 8);
            rolling = 0;
        }
        last = place;
    }
    assert!(rolls >= 5 && sequences.len() >= 5, "{rolls} {sequences:?}");
}

#[test]
fn a_random_decoy_stays_for_25_seconds_unless_the_player_would_see_it() {
    let mut scene = Scene::new();
    scene.teach();
    let step = |scene: &mut Scene| {
        scene
            .world
            .start_random_decoy(SUSPECT, "Player 1", || DECOY);
        scene.advance(50, &[]);
        scene.frame(SUSPECT);
    };
    let mut stays = Vec::new();
    let mut shown = 0;
    for _ in 0..16_000 {
        step(&mut scene);
        if scene.decoy_place().is_some() {
            shown += 50;
        } else if shown > 0 {
            stays.push(std::mem::take(&mut shown));
        }
    }
    let full = stays.iter().filter(|stay| **stay >= 24_900).count();
    assert!(stays.iter().all(|stay| *stay <= 25_100), "{stays:?}");
    assert!(
        stays.len() >= 6 && full * 10 >= stays.len() * 9,
        "{stays:?}"
    );

    for _ in 0..16_000 {
        if scene.decoy_place().is_some() {
            break;
        }
        step(&mut scene);
    }
    let [_, y, _] = scene.decoy_place().unwrap();
    for _ in 0..40 {
        scene.advance(50, &[(SUSPECT, [60.0, y, 94.0])]);
        scene.frame(SUSPECT);
    }
    assert!(scene.decoy_place().is_none());
}

#[test]
fn a_place_in_plain_sight_never_shows_the_decoy() {
    let own_position = [0.0, 0.0, 94.0];
    for place in [
        own_position,
        [-40.0, 0.0, 94.0],
        [45.0, -20.0, 160.0],
        [170.0, 0.0, 94.0],
    ] {
        let mut scene = Scene::new();
        scene.order(Some(place));
        for _ in 0..250 {
            scene.tick(&[]);
            assert!(scene.decoy_place().is_none());
            assert!(
                scene
                    .frame(SUSPECT)
                    .iter()
                    .all(|record| !matches!(record, Sent::Create(_, DECOY, _)))
            );
        }
        scene.now = scene.sync.decoys[&SUSPECT].ends;
        scene.tick(&[]);
        let told = scene
            .world
            .events()
            .into_iter()
            .find_map(|event| match event {
                WorldEvent::DecoyFinished(result) => {
                    Some((result.report.rounds, result.describe()))
                }
                _ => None,
            });
        let (rounds, text) = told.unwrap();
        assert_eq!(rounds, 0);
        assert!(text.contains("was never shown"), "{text}");
    }
}

impl Scene {
    fn act(&mut self, place: [f32; 3], [hide, ai]: [bool; 2]) {
        let behavior = DecoyBehavior::new(hide, ai);
        self.world
            .start_decoy(SUSPECT, "Player 1", 600_000, Some(place), behavior, || {
                DECOY
            })
            .unwrap();
        for _ in 0..100 {
            self.advance(50, &[]);
            self.frame(SUSPECT);
            if self.decoy_place().is_some() {
                return;
            }
        }
        panic!("decoy is not shown");
    }

    fn perform(&mut self, name: &str) -> bool {
        self.perform_action(DecoyAction::named(name).unwrap())
    }

    fn perform_action(&mut self, action: DecoyAction) -> bool {
        assert_eq!(
            self.world.ask_decoy(SUSPECT, DECOY, action.clone()),
            Some(true)
        );
        assert_eq!(
            self.world.ask_decoy(SUSPECT, DECOY, action.clone()),
            Some(false)
        );
        for _ in 0..200 {
            self.advance(50, &[]);
            self.frame(SUSPECT);
            if let Some(answer) = self.world.decoy_answer(SUSPECT, DECOY).unwrap() {
                return answer;
            }
        }
        panic!("{action:?} got no answer");
    }

    fn paces(&mut self, seconds: usize) -> Vec<f32> {
        (0..seconds * 10)
            .map(|_| {
                let [x, y, _] = self.decoy_place().unwrap();
                self.advance(100, &[]);
                self.frame(SUSPECT);
                let [a, b, _] = self.decoy_place().unwrap();
                (x - a).hypot(y - b)
            })
            .collect()
    }

    fn decoy_heading(&self) -> f32 {
        let entity = self.sync.decoys[&SUSPECT].entity.as_ref().unwrap();
        let node = entity.tree.nodes[17].as_ref().unwrap();
        node.reader().read_signed(8).unwrap() as f32 / 127.0 * TAU
    }
}

#[test]
fn a_decoy_can_stay_while_the_player_sees_it() {
    let place = [-40.0, 0.0, 94.0];
    let mut scene = Scene::new();
    scene.teach();
    scene.act(place, [false, true]);
    scene.look(PI / 2.0);
    scene.sync.report_shot(SUSPECT);
    let paces = scene.paces(60);
    assert!(paces.iter().any(|pace| *pace > 0.1));
    let [x, y, _] = scene.decoy_place().unwrap();
    assert!((x - place[0]).hypot(y - place[1]) < 12.5);
    assert_eq!(
        scene.report(),
        DecoyReport {
            rounds: 1,
            ..DecoyReport::default()
        }
    );
    let tree = &mut scene.sync.entities.get_mut(&SUSPECT).unwrap().tree;
    tree.player_sync.vehicle = Some(70);
    scene.paces(3);
    scene.world.set_player_bucket(SUSPECT, 4);
    scene.run(200);
    assert!(scene.decoy_place().is_none());
}

#[test]
fn a_decoy_without_ai_only_does_what_it_is_told() {
    let place = [-40.0, 0.0, 94.0];
    let mut scene = Scene::new();
    scene.teach();
    scene.act(place, [false, false]);
    let heading = scene.decoy_heading();
    assert!(scene.paces(5).iter().all(|pace| *pace < 0.02));
    assert!((scene.decoy_heading() - heading).abs() < 0.01);
    for (name, slowest, fastest) in [
        ("walk", 0.05, 0.25),
        ("walkLeft", 0.05, 0.25),
        ("run", 0.18, 0.6),
    ] {
        let (mut length, start) = (0.0, scene.now);
        for _ in 0..20 {
            let [x, y, _] = scene.decoy_place().unwrap();
            assert!(scene.perform(name), "{name}");
            let [a, b, _] = scene.decoy_place().unwrap();
            length += (x - a).hypot(y - b);
        }
        let pace = length / ((scene.now - start) as f32 / 100.0);
        assert!((slowest..fastest).contains(&pace), "{name} {pace}");
    }
    scene.paces(2);
    for (name, turned) in [
        ("turnLeft", PI / 2.0),
        ("turnRight", -PI / 2.0),
        ("stand", 0.0),
    ] {
        let before = scene.decoy_heading();
        assert!(scene.perform(name));
        scene.paces(2);
        let change = (scene.decoy_heading() - before - turned + PI).rem_euclid(TAU) - PI;
        assert!(change.abs() < 0.11, "{name} {change}");
    }
    let known = scene.world.decoy_coords(SUSPECT, DECOY).unwrap().unwrap();
    assert_eq!(Some(known), scene.decoy_place());
    assert_eq!(scene.world.decoy_coords(SUSPECT, DECOY + 1), None);
    assert!(scene.world.stop_decoy(SUSPECT));
    assert_eq!(scene.world.decoy_answer(SUSPECT, DECOY), None);
    assert_eq!(
        scene.world.ask_decoy(SUSPECT, DECOY, DecoyAction::Stand),
        None
    );
}

#[test]
fn a_decoy_rolls_to_the_side_it_was_told() {
    for ai in [false, true] {
        let mut scene = Scene::new();
        scene.teach_rolls(&[-PI / 2.0, PI / 2.0]);
        scene.act([-40.0, 0.0, 94.0], [false, ai]);
        for (name, expected) in [
            ("rollLeft", -PI / 2.0),
            ("rollRight", PI / 2.0),
            ("rollLeft", -PI / 2.0),
        ] {
            assert!(scene.perform(name), "{name} {ai}");
            let entity = scene.sync.decoys[&SUSPECT].entity.as_ref().unwrap();
            let mut task = entity.tree.nodes[19].as_ref().unwrap().reader();
            task.skip(1).unwrap();
            assert_eq!(task.read(8), Some(1), "{name} {ai}");
            assert!((scene.decoy_heading() - expected).abs() < 0.06);
        }
    }
}

#[test]
fn a_decoy_holds_a_pose_without_a_duration_and_moves_to_a_place() {
    let mut scene = Scene::new();
    scene.teach();
    scene.act([-40.0, 0.0, 94.0], [false, false]);
    let anim = DecoyPose::Anim(DecoyAnim {
        dictionary: 0xd067_b57b,
        clip: 0x820f_e9cb,
        flags: 1,
        blend_in: 8.0,
        blend_out: 8.0,
        start: 0.0,
    });
    assert!(scene.perform_action(DecoyAction::Pose(anim, None)));
    scene.paces(3);
    let nodes = |scene: &Scene| {
        let entity = scene.sync.decoys[&SUSPECT].entity.as_ref().unwrap();
        entity.tree.nodes.clone()
    };
    let recorded = "00100110100101110100000110011110110101011110111000001000001111111010011100101111000000000000000000000000000000100000010101000000101110110110001000000000000000000000";
    let played = nodes(&scene)[20].clone().unwrap();
    let text: String = (0..played.len)
        .scan(played.reader(), |bits, _| Some(bits.read(1)?.to_string()))
        .collect();
    assert_eq!(text, recorded);
    assert_eq!(nodes(&scene)[19].as_ref().unwrap().len, 66);
    assert!(scene.perform("stop"));
    scene.paces(1);
    assert_eq!(nodes(&scene)[19].as_ref().unwrap().len, 9);
    let place = [-37.0, 2.0, 94.0];
    assert!(scene.perform_action(DecoyAction::Move(place)));
    scene.paces(1);
    let [x, y, _] = scene.decoy_place().unwrap();
    assert!((x - place[0]).hypot(y - place[1]) < 0.1, "{x} {y}");
}

#[test]
fn a_decoy_says_when_it_cannot_do_something() {
    let mut scene = Scene::new();
    scene.act([-40.0, 0.0, 94.0], [false, false]);
    for (name, done) in [("run", false), ("rollLeft", false), ("turnLeft", true)] {
        assert_eq!(scene.perform(name), done, "{name}");
    }
}

#[test]
fn a_decoy_with_ai_goes_on_by_itself_after_an_action() {
    let mut scene = Scene::new();
    scene.teach();
    scene.act([-40.0, 0.0, 94.0], [false, true]);
    for _ in 0..5 {
        assert!(scene.perform("turnLeft"));
    }
    assert!(scene.paces(60).iter().filter(|pace| **pace > 0.05).count() > 100);
}

#[test]
fn a_hiding_decoy_is_never_visible_while_it_is_told_to_run() {
    let from = [0.0, 0.0, 94.0];
    let mut scene = Scene::new();
    scene.teach();
    scene.act([50.0, 91.0, 94.0], [true, false]);
    let (mut shown, mut done) = (0, 0);
    for _ in 0..1200 {
        scene
            .world
            .ask_decoy(SUSPECT, DECOY, DecoyAction::named("run").unwrap());
        scene.aim(from, 0.0);
        let answer = scene.world.decoy_answer(SUSPECT, DECOY).unwrap();
        done += usize::from(answer == Some(true));
        shown += usize::from(scene.decoy_place().is_some());
    }
    assert!(shown > 1000 && done > 10, "{shown} {done}");
}

#[test]
fn a_decoy_that_stays_needs_a_place() {
    let (_sync, world) = big_world(1);
    world.decoy_orders(DecoySupport::Ready);
    let stays = DecoyBehavior::new(false, true);
    let error = world.start_decoy(1, "Player", 1000, None, stays, || DECOY);
    assert!(error.unwrap_err().contains("needs a place"));
}

#[test]
fn a_place_behind_a_wall_shows_the_decoy_soon_and_only_while_it_is_hidden() {
    let mut scene = Scene::new();
    scene.teach();
    scene.order(Some(HIDDEN));
    while scene.decoy_place().is_none() {
        scene.tick(&[]);
        assert!(scene.sync.decoys.contains_key(&SUSPECT));
    }
    let object = scene.sync.decoys[&SUSPECT].object;
    let created = |records: &[Sent]| {
        records
            .iter()
            .any(|record| matches!(record, Sent::Create(id, DECOY, _) if *id == object))
    };
    assert!(created(&scene.frame(SUSPECT)));
    let start = scene.decoy_place().unwrap();
    for (actual, expected) in start.into_iter().zip(HIDDEN) {
        assert!((actual - expected).abs() < 0.05);
    }
    for _ in 0..3000 {
        scene.tick(&[]);
        scene.frame(SUSPECT);
        let [x, y, _] = scene.decoy_place().expect("stays shown");
        let away = (x - HIDDEN[0]).hypot(y - HIDDEN[1]);
        assert!(away < 12.5, "{away}");
    }
    assert_eq!((scene.report().rounds, scene.report().looked), (1, 0));

    let mut removed = false;
    let walk = |step: i32| [step as f32 * 0.02, step as f32 * 0.14, 94.0];
    for step in 0..=900 {
        let from = walk(step);
        scene.tick(&[(SUSPECT, from)]);
        scene.assert_hidden_from(from, [0.0, 0.0, 0.65]);
        removed |= scene.frame(SUSPECT).contains(&Sent::Remove(object));
    }
    assert!(removed && scene.decoy_place().is_none());
    let mut returned = false;
    for step in (0..=900).rev() {
        scene.tick(&[(SUSPECT, walk(step))]);
        returned |= created(&scene.frame(SUSPECT));
    }
    scene.run(1500);
    assert!(returned && scene.decoy_place().is_some());

    for (bucket, shown) in [(4, false), (0, true)] {
        scene.world.set_player_bucket(SUSPECT, bucket);
        scene.run(1500);
        assert_eq!(scene.decoy_place().is_some(), shown);
    }
    scene.now = scene.sync.decoys[&SUSPECT].ends;
    scene.tick(&[]);
    assert!(scene.sync.decoys.is_empty());
    assert!(scene.frame(SUSPECT).contains(&Sent::Remove(object)));
    assert_eq!(scene.finished(), [true]);
}

#[test]
fn a_look_at_a_given_place_behind_a_wall_is_reported() {
    let mut scene = Scene::new();
    scene.order(Some(HIDDEN));
    scene.run(1000);
    assert_eq!(scene.report().looked, 0);
    scene.look(-PI / 2.0);
    scene.run(1000);
    assert_eq!((scene.report().looked, scene.report().prefired), (1, 0));
    scene.sync.report_shot(SUSPECT);
    scene.run(100);
    assert_eq!(scene.report().prefired, 1);
    let shots: Vec<_> = scene
        .world
        .events()
        .into_iter()
        .filter_map(|event| match event {
            WorldEvent::DecoyShot(player, shot) => Some((player, shot)),
            _ => None,
        })
        .collect();
    let [(SUSPECT, shot)] = shots[..] else {
        panic!("{shots:?}");
    };
    assert!(!shot.hit && !shot.random && (shot.distance - 50.0).abs() < 1.0);
}

#[test]
fn only_shots_aimed_at_the_hidden_decoy_count_as_prefire() {
    let mut scene = Scene::new();
    scene.start();
    for real in [true, false] {
        for (yaw, shoots) in [
            (-PI / 2.0, false),
            (PI, true),
            (-PI / 2.0 + 0.2, true),
            (-PI / 2.0, true),
        ] {
            scene.look(PI);
            scene.sync.report_shot(SUSPECT);
            scene.run(40);
            scene.round(real);
            scene.look(yaw);
            scene.tick(&[]);
            if shoots {
                scene.sync.report_shot(SUSPECT);
            }
            scene.tick(&[]);
            scene.end_round();
            scene.frame(SUSPECT);
            scene.run(600);
            scene.wait();
        }
    }
    assert_eq!(
        scene.report(),
        DecoyReport {
            rounds: 4,
            prefired: 1,
            control_rounds: 4,
            control_prefired: 1,
            ..DecoyReport::default()
        }
    );
}

#[test]
fn a_shot_at_the_edge_counts_while_the_decoy_comes_towards_it() {
    let from = [0.0, 40.0, 94.0];
    let eye = [0.0, 40.0, 94.65];
    let corner = yaw_to([from[0], from[1]], CORNER);
    for (beyond, expected) in [(0.0, 1), (0.5, 0)] {
        let mut scene = Scene::new();
        scene.teach();
        scene.order(Some([35.0, 57.5, 94.0]));
        for _ in 0..40 {
            scene.tick(&[(SUSPECT, from)]);
            scene.frame(SUSPECT);
        }
        for step in 0..1200 {
            let yaw = corner + beyond + (step % 8) as f32 * 0.02;
            let place = scene.decoy_place().unwrap_or(HIDDEN);
            if degrees_off([PI / 2.0, 0.0, yaw], eye, place) > 7.0 {
                scene.sync.report_shot(SUSPECT);
            }
            scene.look(yaw);
            scene.advance(50, &[]);
            scene.frame(SUSPECT);
        }
        assert_eq!(scene.report().prefired, expected, "{beyond}");
    }
}

#[test]
fn players_are_only_learned_from_while_learning_is_on_or_a_test_runs() {
    for (enabled, during_test, learned) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
    ] {
        let mut scene = Scene::new();
        scene.sync.settings.decoy_learning = enabled;
        if during_test {
            scene.order(None);
        }
        scene.stand_at(HIDDEN);
        scene.advance(300_000, &[]);
        std::thread::sleep(Duration::from_millis(50));
        if !enabled {
            assert!(!scene.saved().exists());
        }
        if !during_test {
            scene.order(None);
            scene.tick(&[]);
        }
        scene.try_round(true);
        assert_eq!(scene.round_at(HIDDEN), learned);
    }
}

#[test]
fn learned_movement_is_saved_loaded_and_checked() {
    let mut scene = Scene::new();
    scene.teach();
    scene.teach_rolls(&[0.0, 1.0]);
    for step in 0..40 {
        scene.sync.settings.decoy_learning = true;
        scene.advance(100, &[(2, [40.0 + step as f32 * 1.2, 20.0, 94.0])]);
        assert!(!scene.saved().exists());
    }
    scene.advance(300_000, &[(2, AWAY)]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !scene.saved().exists() {
        assert!(Instant::now() < deadline, "never saved");
        std::thread::sleep(Duration::from_millis(5));
    }
    let data = fs::read(scene.saved()).unwrap();
    let saved: Saved = rmp_serde::from_slice(&data).unwrap();
    let (version, build, clips, spots, rolls) = &saved;
    assert_eq!(rolls.len(), 2);
    assert_eq!(*build, 3889);
    assert!(clips.len() > 60 && spots.len() > 30);
    for ([side, front], ..) in clips.iter().flatten() {
        assert!(side.hypot(*front) <= 0.9);
    }
    assert!(clips.iter().all(|clip| clip.len() == 10));
    assert!(
        spots
            .iter()
            .all(|[x, y, _]| !((55.0..90.0).contains(x) && (19.9..20.1).contains(y)))
    );

    let starts = |data: &[u8]| {
        let mut scene = Scene::new();
        scene.tick(&[(2, AWAY)]);
        fs::write(scene.saved(), data).unwrap();
        scene.order(None);
        scene.tick(&[]);
        let moved = scene.try_round(true)
            && (0..30).any(|_| {
                scene.try_round(true);
                let start = scene.decoy_place();
                (0..150).any(|_| {
                    scene.advance(50, &[]);
                    scene.frame(SUSPECT);
                    match (start, scene.decoy_place()) {
                        (Some([x, y, _]), Some([a, b, _])) => (x - a).hypot(y - b) > 0.3,
                        _ => false,
                    }
                })
            });
        if !moved {
            scene.stand_at(HIDDEN);
            assert!(scene.try_round(true), "learns again");
        }
        moved
    };
    assert!(starts(&data));
    let without_rolls = (version, build, clips, spots);
    assert!(starts(&rmp_serde::to_vec(&without_rolls).unwrap()));
    let changed = |change: fn(&mut Saved)| {
        let mut saved = (
            *version,
            *build,
            clips.clone(),
            spots.clone(),
            rolls.clone(),
        );
        change(&mut saved);
        rmp_serde::to_vec(&saved).unwrap()
    };
    for damaged in [
        Vec::new(),
        b"not a learning file".to_vec(),
        vec![0x94, 1, 0xdd, 0xff, 0xff, 0xff, 0xff],
        data[..data.len() / 2].to_vec(),
        changed(|saved| saved.0 += 1),
        changed(|saved| saved.2[0].truncate(9)),
        changed(|saved| saved.2[0][3].0 = [0.8, 0.8]),
        changed(|saved| saved.2[0][3].0[0] = f32::NAN),
        changed(|saved| saved.2[0][3].1 = f32::INFINITY),
        changed(|saved| saved.2[0][3].4.as_mut().unwrap().len = 4000),
        changed(|saved| saved.3[0][2] = f32::NAN),
        changed(|saved| saved.3[0][0] = 30_000.0),
        changed(|saved| saved.1 = 3095),
        changed(|saved| saved.4[0].0 = f32::NAN),
        changed(|saved| saved.4[0].2.truncate(5)),
        changed(|saved| saved.4[0].3[0].as_mut().unwrap().len = 4000),
        changed(|saved| saved.2 = vec![saved.2[0].clone(); 12_001]),
    ] {
        assert!(!starts(&damaged));
    }
}

#[test]
fn random_tests_pick_everyone_in_turn_and_never_more_than_three_at_once() {
    let mut scene = Scene::with_players(8);
    let places: Vec<_> = (4..=8).map(|id| (id, [f32::from(id), 0.0, 94.0])).collect();
    scene.tick(&places);
    let pick = |scene: &mut Scene| {
        scene.now += 10_000;
        let id = scene.sync.random_suspect(scene.now)?;
        scene.sync.count_random_test(id);
        Some(id)
    };
    assert_eq!(pick(&mut scene), None);
    scene.sync.settings.random_tests = true;
    assert_eq!(pick(&mut scene), None);
    scene.teach();
    scene.sync.learner.repeat_for_test(1199);
    assert_eq!(pick(&mut scene), None);
    scene.sync.learner.repeat_for_test(1200);
    scene.now += 30_000;
    scene.world.refresh_fog_bypass(None, |id| id == 7);
    let tree = &mut scene.sync.entities.get_mut(&8).unwrap().tree;
    tree.player_sync.vehicle = Some(70);
    for _ in 0..3 {
        let picked: BTreeSet<_> = (0..6).filter_map(|_| pick(&mut scene)).collect();
        assert_eq!(picked, (1..=6).collect());
        scene.now += 9_999;
        assert_eq!(scene.sync.random_suspect(scene.now), None);
    }
    let mut tested = Vec::new();
    for running in 0..3 {
        assert_eq!(scene.world.random_decoys(), running);
        let id = pick(&mut scene).unwrap();
        assert!(!tested.contains(&id));
        tested.push(id);
        scene.world.start_random_decoy(id, "Player", || DECOY + id);
        scene.tick(&[]);
    }
    assert_eq!(pick(&mut scene), None);
    assert!(scene.world.stop_decoy(tested[0]));
    scene.tick(&[]);
    assert!(pick(&mut scene).is_some_and(|id| !tested[1..].contains(&id)));
    let reports = scene
        .world
        .events()
        .into_iter()
        .filter_map(|event| match event {
            WorldEvent::DecoyFinished(result) => {
                Some((result.report.random, result.worth_telling()))
            }
            _ => None,
        });
    assert_eq!(reports.collect::<Vec<_>>(), [(true, false)]);
}

#[test]
fn requests_about_the_decoy_from_the_suspect_are_harmless() {
    let mut scene = Scene::new();
    let object = scene.start();
    for arq in [false, true] {
        scene.sync.update_settings(ReplicationSettings {
            arq,
            ..scene.sync.settings
        });
        scene.round(true);
        scene.frame(SUSPECT);
        let frame = scene.sync.players[&SUSPECT].server_frame;
        let owns = |id| scene.objects.lock().unwrap().owns(SUSPECT, id);
        let owned = scene.sync.players[&SUSPECT].owned.clone();
        let clones = vec![
            create(object),
            position_at(object, [1.0, 2.0, 94.0]),
            ClientClone::Takeover {
                object_id: object,
                client_id: SUSPECT,
            },
            ClientClone::Remove {
                object_id: object,
                uniqifier: 14,
            },
        ];
        scene
            .sync
            .handle_clones(SUSPECT, clones, owns, scene.now)
            .unwrap();
        assert!(!scene.sync.entities.contains_key(&object));
        assert_eq!(scene.sync.players[&SUSPECT].owned, owned);
        assert!(!scene.sync.can_request_control(SUSPECT, DECOY, object));
        assert!(!scene.sync.can_take_over(SUSPECT, DECOY, object));
        assert!(
            scene
                .sync
                .transfer_entity(DECOY, SUSPECT, object)
                .is_empty()
        );
        if arq {
            scene
                .sync
                .handle_ack(SUSPECT, &frame_ack(frame, &[], &[object]));
        } else {
            let mut nak = rage_hash(b"gameStateNAck".iter().copied())
                .to_le_bytes()
                .to_vec();
            nak.push(12);
            nak.extend(frame.to_le_bytes());
            nak.push(1);
            nak.extend(object.to_le_bytes());
            assert!(scene.sync.handle_nak(SUSPECT, &nak));
        }
        let mut created = false;
        for _ in 0..12 {
            scene.tick(&[]);
            created |= scene
                .frame(SUSPECT)
                .iter()
                .any(|record| matches!(record, Sent::Create(id, DECOY, _) if *id == object));
        }
        assert!(created);
        assert!(scene.world.set_state_bag(b"global", b"key", &[1], true));
        assert!(!scene.world.set_state_bag(
            format!("entity:{object}").as_bytes(),
            b"key",
            &[1],
            true
        ));
        scene
            .sync
            .state_bag_updates(SUSPECT, &mut SentBags::default());
        scene.end_round();
        for _ in 0..30 {
            scene.tick(&[]);
            scene.frame(SUSPECT);
        }
        scene
            .sync
            .players
            .get_mut(&SUSPECT)
            .unwrap()
            .pending_removals
            .clear();
    }
}

#[test]
fn the_decoy_works_with_the_shared_index_and_several_threads() {
    let mut scene = Scene::new();
    let object = scene.start();
    scene.round(true);
    let mut created = 0;
    let mut updated = 0;
    for _ in 0..40 {
        scene.tick(&[]);
        scene.sync.frame_work = std::time::Duration::from_secs(1);
        let index = scene.sync.spatial_index();
        let frames = scene.sync.frames_for_tick(
            &[1, 2, 3],
            scene.now,
            None,
            &BTreeSet::new(),
            index.as_ref(),
            4,
            None,
        );
        for (position, frame) in frames.into_iter().enumerate() {
            for record in sent(&frame.unwrap()) {
                if record.object() == object {
                    assert_eq!(position, 0);
                    created += usize::from(matches!(record, Sent::Create(..)));
                    updated += usize::from(matches!(record, Sent::Sync(..)));
                }
            }
        }
    }
    assert_eq!(created, 1);
    assert!(updated >= 3);
}

#[test]
fn a_hit_on_the_decoy_is_counted_and_kept_from_scripts() {
    let scene = Scene::new();
    let mut sync = OneSync::for_test(3);
    sync.set_script_world(scene.world.clone());
    let Scene {
        sync: replication,
        world,
        now,
        ..
    } = scene;
    sync.replication = replication;
    sync.replication.run_decoys(now, &sync.objects);
    assert!(
        world
            .start_decoy(
                SUSPECT,
                "Player 1",
                600_000,
                None,
                DecoyBehavior::default(),
                || DECOY
            )
            .is_ok()
    );
    sync.replication.run_decoys(now, &sync.objects);
    let hit = |targets: &[u16]| {
        let mut body = vec![targets.len() as u8];
        body.extend(targets.iter().flat_map(|id| id.to_le_bytes()));
        body.extend(rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
        body.extend([1, 0, 0]);
        body.extend(crate::server::onesync::HEADSHOT);
        body
    };
    let takes = |sender: u16, targets: &[u16]| {
        let body = hit(targets);
        let event = sync.read_game_event(sender, &body).unwrap();
        assert!(!sync.can_route_game_event(sender, DECOY, &event, None));
        sync.takes_decoy_hit(sender, &event)
    };
    assert!(takes(SUSPECT, &[DECOY]));
    assert!(!takes(SUSPECT, &[DECOY, 2]));
    assert!(!takes(SUSPECT, &[2]));
    assert!(!takes(2, &[DECOY]));
    assert_eq!(world.update_decoy(SUSPECT, |report| report.shots), Some(2));
}

#[test]
fn missing_requirements_and_wrong_values_are_explained() {
    let order = |world: &ScriptWorld, id: u16, duration, place| {
        world
            .start_decoy(
                id,
                "Player",
                duration,
                place,
                DecoyBehavior::default(),
                || DECOY + id,
            )
            .err()
            .unwrap_or_default()
    };
    let world = ScriptWorld::default();
    assert!(order(&world, 1, 600_000, None).contains("set onesync on"));
    world.decoy_orders(DecoySupport::NoMap);
    assert!(order(&world, 1, 600_000, None).contains("set sv_enableFogOfWar true"));
    world.decoy_orders(DecoySupport::Ready);
    assert!(order(&world, 1, 600_000, None).contains("has not spawned yet"));
    assert!(!world.stop_decoy(1));

    let (_sync, world) = big_world(9);
    world.decoy_orders(DecoySupport::Ready);
    for duration in [i32::MIN, -1, 0, 3_600_001, i32::MAX] {
        assert!(order(&world, 1, duration, None).contains("from 1 to 3600000"));
    }
    for place in [
        [f32::NAN, 0.0, 0.0],
        [0.0, f32::INFINITY, 0.0],
        [30_000.0, 0.0, 0.0],
        [0.0, 0.0, 2_700.0],
    ] {
        assert!(order(&world, 1, 600_000, Some(place)).contains("outside the world"));
    }
    for id in 1..=8 {
        assert_eq!(order(&world, id, 600_000, None), "");
    }
    assert!(order(&world, 1, 600_000, None).contains("already running"));
    assert!(order(&world, 9, 600_000, None).contains("Only 8 decoy tests"));
}

#[test]
fn fisher_test_matches_known_values_and_needs_enough_rounds() {
    for ([looked, rounds, control_looked, control_rounds], expected) in [
        ([8, 10, 1, 6], 0.024_475_524),
        ([3, 4, 1, 4], 0.242_857_143),
        ([0, 8, 0, 8], 1.0),
        ([8, 8, 0, 8], 1.0 / 12_870.0),
        ([1, 8, 8, 8], 1.0),
        ([0, 0, 0, 0], 1.0),
    ] {
        let table = DecoyReport {
            rounds,
            control_rounds,
            looked,
            control_looked,
            prefired: looked,
            control_prefired: control_looked,
            ..DecoyReport::default()
        };
        for chance in [table.look_chance(), table.prefire_chance()] {
            assert!((chance - expected).abs() < 1e-6, "{chance}");
        }
    }
    for (looked, prefired) in [(true, false), (false, true), (true, true)] {
        let mut table = DecoyReport::default();
        let round = |real: bool| Outcome {
            real,
            looked: real && looked,
            prefired: real && prefired,
        };
        for _ in 0..7 {
            table.record(round(true));
            table.record(round(false));
        }
        assert!(!table.suspicious);
        assert!(table.look_chance().min(table.prefire_chance()) < 0.005);
        table.record(round(true));
        assert!(!table.suspicious);
        table.record(round(false));
        assert!(table.suspicious);
    }
    let mut table = DecoyReport::default();
    for index in 0..20 {
        for real in [true, false] {
            table.record(Outcome {
                real,
                looked: index % 2 == 0,
                prefired: index % 3 == 0,
            });
        }
    }
    assert!(!table.suspicious);
}

#[test]
fn a_full_memory_keeps_a_fair_share_of_every_player() {
    let mut scene = Scene::new();
    scene.teach();
    scene.sync.learner.repeat_for_test(12_000);
    assert_eq!(scene.sync.learner.shares_for_test(), [(2, 12_000)]);
    scene.sync.settings.decoy_learning = true;
    for step in 0..400 {
        let y = 9.0 + (step as f32 * 0.03).sin() * 8.0;
        scene.advance(100, &[(3, [0.0, y, 94.0])]);
    }
    let shares = scene.sync.learner.shares_for_test();
    assert_eq!(shares.iter().map(|(_, count)| count).sum::<usize>(), 12_000);
    let learned = shares.iter().find(|(id, _)| *id == 3).unwrap().1;
    assert!(learned >= 35, "{shares:?}");
}

#[test]
fn a_manual_test_replaces_a_random_one() {
    let mut scene = Scene::new();
    assert!(
        scene
            .world
            .start_random_decoy(SUSPECT, "Player 1", || DECOY)
    );
    scene.tick(&[]);
    assert!(
        !scene
            .world
            .start_random_decoy(SUSPECT, "Player 1", || DECOY)
    );
    let manual = |scene: &Scene| {
        scene.world.start_decoy(
            SUSPECT,
            "Player 1",
            600_000,
            None,
            DecoyBehavior::default(),
            || DECOY + 1,
        )
    };
    assert!(manual(&scene).is_ok());
    assert!(manual(&scene).is_err());
    scene.tick(&[]);
    scene.tick(&[]);
    assert_eq!(scene.finished(), [false]);
    assert_eq!(scene.sync.decoys[&SUSPECT].id, DECOY + 1);
    assert!(!scene.report().random);
}

#[test]
fn uncertain_data_takes_the_decoy_away() {
    type Change = fn(&mut Scene);
    let changes: [(&str, Change); 6] = [
        ("camera far away", |scene| scene.camera = [0.0, -9.0, 1.2]),
        ("slow connection", |scene| {
            scene.sync.report_latency(SUSPECT, 900);
        }),
        ("script lets the player see through walls", |scene| {
            scene.world.set_player_visibility(SUSPECT, true, true);
        }),
        ("maps changed", |scene| scene.sync.maps_changed = true),
        ("is under the ground", |scene| {
            scene.tick(&[(SUSPECT, [0.0, 0.0, 60.0])]);
        }),
        ("falls fast", |scene| {
            for step in 0..10 {
                let z = 134.0 - step as f32 * 4.0;
                scene.advance(100, &[(SUSPECT, [0.0, 0.0, z])]);
            }
        }),
    ];
    for (name, change) in changes {
        let mut scene = Scene::new();
        scene.start();
        scene.round(true);
        scene.frame(SUSPECT);
        change(&mut scene);
        for _ in 0..20 {
            scene.tick(&[]);
        }
        assert!(scene.decoy_place().is_none(), "{name}");
    }
}

#[test]
fn a_place_must_stay_hidden_for_a_while_before_the_decoy_appears() {
    let mut scene = Scene::new();
    scene.order(Some(HIDDEN));
    let begin = scene.now;
    while scene.decoy_place().is_none() {
        scene.tick(&[]);
        assert!(scene.now - begin < 2000);
    }
    assert!(scene.now - begin >= 500);

    let mut scene = Scene::new();
    scene.order(Some([-40.0, 0.0, 94.0]));
    for step in 0..100 {
        let height = if step % 10 == 0 { 60.0 } else { 94.0 };
        scene.tick(&[(SUSPECT, [0.0, 0.0, height])]);
        assert!(scene.decoy_place().is_none());
    }
}
