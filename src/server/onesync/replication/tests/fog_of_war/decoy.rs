use std::{collections::BTreeSet, f32::consts::PI, sync::Mutex};

use super::*;
use crate::server::onesync::{
    control::{ObjectIds, REQUEST_OBJECT_IDS},
    replication::decoy::{Phase, Round, concealed, degrees_off},
    world::{DecoyReport, DecoySupport},
};

const SUSPECT: u16 = 1;
const DECOY: u16 = 900;
const HIDDEN: [f32; 3] = [50.0, 0.0, 94.0];
const START: u64 = 1_000_000;

struct Scene {
    sync: Replication,
    world: ScriptWorld,
    objects: Mutex<ObjectIds>,
    now: u64,
    _root: tempfile::TempDir,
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

fn camera(yaw: f32) -> NodeData {
    let angle = |radians: f32| (radians / std::f32::consts::TAU * 511.0).round() as i32;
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

impl Scene {
    fn new() -> Self {
        let root = map();
        let (mut sync, world) = big_world(3);
        sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
        sync.settings.fog_of_war = true;
        for id in 1..=3 {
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
            _root: root,
        };
        scene.tick(&[(1, [0.0, 0.0, 94.0]), (2, HIDDEN), (3, [0.0, 9.0, 94.0])]);
        scene
    }

    fn tick(&mut self, positions: &[(u16, [f32; 3])]) {
        self.now += 20;
        for &(id, position) in positions {
            self.sync
                .handle_clones(id, vec![position_at(id, position)], |_| true, self.now);
        }
        for entity in self.sync.entities.values_mut() {
            entity.last_received = self.now;
        }
        self.sync.follow_players(self.now);
        self.sync.run_decoys(self.now, &self.objects);
    }

    fn run(&mut self, millis: u64) {
        for _ in 0..millis / 20 {
            self.tick(&[]);
            self.frame(SUSPECT);
        }
    }

    fn record(&mut self, path: impl Fn(f32) -> [f32; 3]) {
        for step in 0..=200 {
            self.now += 80;
            self.tick(&[(2, path(step as f32 / 200.0))]);
            self.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(u64::MAX);
        }
        self.tick(&[(2, [140.0, 0.0, 94.0])]);
        self.run(400);
    }

    fn order(&self, place: Option<[f32; 3]>) {
        self.world
            .start_decoy(SUSPECT, "Player 1", 600_000, place, || DECOY)
            .unwrap();
    }

    fn start(&mut self) -> u16 {
        self.order(None);
        self.record(|_| HIDDEN);
        assert_eq!(self.sync.decoys[&SUSPECT].tracks.len(), 3);
        self.sync.decoys[&SUSPECT].object
    }

    fn round(&mut self, real: bool) {
        self.round_at(real, HIDDEN);
    }

    fn round_at(&mut self, real: bool, place: [f32; 3]) {
        let before = self.report();
        self.world
            .update_decoy(SUSPECT, |report| {
                report.rounds = if real { 0 } else { 2 };
                report.control_rounds = if real { 2 } else { 0 };
            })
            .unwrap();
        for _ in 0..200 {
            self.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(0);
            self.tick(&[]);
            if self.active().is_some() {
                break;
            }
        }
        self.world
            .update_decoy(SUSPECT, |report| *report = before)
            .unwrap();
        let round = self.active().expect("round started");
        assert_eq!(round.real, real);
        for (axis, expected) in place.into_iter().enumerate() {
            assert!((round.place[axis] - expected).abs() < 0.05);
        }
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
        let now = self.now;
        if let Phase::Round(round) = &mut self.sync.decoys.get_mut(&SUSPECT).unwrap().phase {
            round.ends = now;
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
    assert_eq!(tree.nodes[17].as_ref().unwrap().bits, [0x22, 0x22]);
    assert_eq!(tree.nodes[19].as_ref().unwrap().len, 9);
    assert_eq!(tree.nodes[18].as_ref().unwrap().len, 9);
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
    assert!(hidden(HIDDEN, 4.5));
    assert!(!hidden([20.0, 0.0, 94.0], 3.0));
    let corner = [50.0, 108.0, 94.0];
    assert!(!map.player_visible([0.0, 0.0, 94.65], [0.0, 0.0, 94.65], corner, true));
    assert!(!hidden(corner, 3.0));
    let ahead = [std::f32::consts::FRAC_PI_2, 0.0, 0.0];
    assert!(degrees_off(ahead, [0.0; 3], [0.0, 30.0, 0.0]) < 1.0);
    assert!((degrees_off(ahead, [0.0; 3], [30.0, 0.0, 0.0]) - 90.0).abs() < 1.0);
    assert!(degrees_off([0.0; 3], [0.0; 3], [0.0, 30.0, 0.0]) < 1.0);

    scene.look(-PI / 2.0);
    for _ in 0..20 {
        scene.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(0);
        scene.tick(&[]);
        assert!(scene.active().is_none());
    }
    scene.record(|_| [140.0, 0.0, 120.0]);
    let tracks = &scene.sync.decoys[&SUSPECT].tracks;
    assert!(tracks.values().all(|track| track[0].position[2] < 95.0));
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
fn the_decoy_repeats_the_recorded_walk_of_a_real_player() {
    let mut scene = Scene::new();
    scene.order(None);
    let from = [50.0, -19.0, 94.0];
    let y = |entity: &Entity| entity.tree.decoded_position(PLAYER_TYPE).unwrap()[1];
    scene.record(|part| [from[0], from[1] + 30.0 * part, from[2]]);
    scene.look(PI);
    for real in [true, false] {
        scene.round_at(real, from);
        scene.run(5000);
        let place = scene.active().expect("walk stays hidden").place;
        assert!((place[1] + 11.5).abs() < 0.5, "{place:?}");
        let entity = scene.sync.decoys[&SUSPECT].entity.as_ref();
        assert_eq!(entity.is_some(), real);
        if let Some(entity) = entity {
            assert!((y(entity) - place[1]).abs() < 0.2);
            assert_eq!(entity.tree.nodes[18].as_ref().unwrap().len, 9);
        }
        scene.end_round();
        scene.frame(SUSPECT);
        scene.run(600);
    }

    let mut scene = Scene::new();
    scene.order(None);
    scene.record(|part| [50.0, 120.0 * part, 94.0]);
    for _ in 0..100 {
        scene.sync.decoys.get_mut(&SUSPECT).unwrap().phase = Phase::Waiting(0);
        scene.tick(&[]);
        assert!(scene.active().is_none(), "walks out of cover");
    }
}

#[test]
fn a_given_place_shows_the_decoy_at_once_and_until_the_end_of_the_test() {
    let own_position = [0.0, 0.0, 94.0];
    for place in [own_position, [-40.0, 0.0, 94.0], [45.0, -20.0, 160.0]] {
        let mut scene = Scene::new();
        scene.order(Some(place));
        scene.tick(&[]);
        let object = scene.sync.decoys[&SUSPECT].object;
        assert!(
            scene
                .frame(SUSPECT)
                .iter()
                .any(|record| matches!(record, Sent::Create(id, DECOY, _) if *id == object))
        );
        let heading = |scene: &Scene| {
            let tree = &scene.sync.decoys[&SUSPECT].entity.as_ref().unwrap().tree;
            let position = tree.decoded_position(PLAYER_TYPE).unwrap();
            for (actual, expected) in position.into_iter().zip(place) {
                assert!((actual - expected).abs() < 0.05);
            }
            tree.nodes[17].as_ref().unwrap().bits.clone()
        };
        let mut headings = BTreeSet::from([heading(&scene)]);
        for _ in 0..15 {
            scene.run(2000);
            headings.insert(heading(&scene));
        }
        assert!(headings.len() > 1);
        assert_eq!((scene.report().rounds, scene.report().looked), (1, 0));

        for (bucket, shown) in [(4, false), (0, true)] {
            scene.world.set_player_bucket(SUSPECT, bucket);
            scene.run(1000);
            assert_eq!(scene.sync.decoys[&SUSPECT].entity.is_some(), shown);
        }
        scene.now = scene.sync.decoys[&SUSPECT].ends;
        scene.tick(&[]);
        assert!(scene.sync.decoys.is_empty());
        assert!(scene.frame(SUSPECT).contains(&Sent::Remove(object)));
        assert_eq!(scene.finished(), [true]);
    }
}

#[test]
fn a_look_at_a_given_place_counts_only_through_a_wall() {
    for (place, yaw, expected) in [(HIDDEN, -PI / 2.0, 1), ([-40.0, 0.0, 94.0], PI / 2.0, 0)] {
        let mut scene = Scene::new();
        scene.order(Some(place));
        scene.run(1000);
        assert_eq!(scene.report().looked, 0);
        scene.look(yaw);
        scene.run(1000);
        assert_eq!(scene.report().looked, expected);
    }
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
            .start_decoy(SUSPECT, "Player 1", 600_000, None, || DECOY)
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
            .start_decoy(id, "Player", duration, place, || DECOY + id)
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
    let report = |looked, rounds, control_looked, control_rounds| DecoyReport {
        rounds,
        looked,
        control_rounds,
        control_looked,
        ..DecoyReport::default()
    };
    for (table, expected) in [
        (report(8, 10, 1, 6), 0.024_475_524),
        (report(3, 4, 1, 4), 0.242_857_143),
        (report(0, 8, 0, 8), 1.0),
        (report(8, 8, 0, 8), 1.0 / 12_870.0),
        (report(1, 8, 8, 8), 1.0),
        (report(0, 0, 0, 0), 1.0),
    ] {
        assert!(
            (table.chance() - expected).abs() < 1e-6,
            "{}",
            table.chance()
        );
    }
    let mut table = DecoyReport::default();
    for _ in 0..7 {
        table.record(true, true);
        table.record(false, false);
    }
    assert!(!table.suspicious && table.chance() < 0.01);
    table.record(true, true);
    assert!(!table.suspicious);
    table.record(false, false);
    assert!(table.suspicious);
}
