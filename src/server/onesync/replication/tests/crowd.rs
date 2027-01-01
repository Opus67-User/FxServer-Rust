use super::*;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

const TICK: u64 = 20;
const VEHICLES: u16 = 8;
const PEDS: u16 = 2;
const PROPS: u16 = 4;
const OWNED: u16 = VEHICLES + PEDS + PROPS;

fn random(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

fn noise(seed: &mut u32, len: usize) -> NodeData {
    let mut bits = BitOutput::default();
    bits.write(len % 8, 0);
    for _ in 0..len / 8 {
        bits.write(8, (random(seed) >> 8) as usize & 0xff);
    }
    NodeData {
        bits: bits.bytes,
        len,
    }
}

fn place(tree: &mut SyncTree, sector: usize, offset: usize, player: bool, [x, y]: [f32; 2]) {
    let split = |value: f32| {
        let value = value / 54.0 + 512.0;
        (value as usize, (value.fract() * 4095.0) as usize)
    };
    let ((east, x), (north, y)) = (split(x), split(y));
    let mut cells = BitOutput::default();
    cells.write(10, east);
    cells.write(10, north);
    cells.write(6, 25);
    let mut offsets = BitOutput::default();
    offsets.write(usize::from(player), 0);
    for value in [x, y, 1800] {
        offsets.write(12, value);
    }
    for (index, data) in [(sector, cells), (offset, offsets)] {
        tree.nodes[index] = Some(NodeData {
            len: data.offset,
            bits: data.bytes,
        });
    }
}

fn update(object_id: u16, tree: &SyncTree) -> ClientClone {
    let mut bits = BitOutput::default();
    bits.write(1, 1);
    emit_client_update(tree.schema, &mut bits, &tree.nodes, true);
    ClientClone::Sync {
        object_id,
        uniqifier: 14,
        payload: bits.bytes,
    }
}

fn full_tree(object: u16, kind: u8, position: [f32; 2], seed: &mut u32) -> ClientClone {
    let mut tree = SyncTree::empty(entity_schema(kind, false).unwrap());
    let (skipped, sector, offset): (&[usize], _, _) = match kind {
        PLAYER_TYPE => (&[0, 4, 5, 8, 12, 30], 28, 29),
        0 => (&[0, 10, 13], 16, 17),
        6 => (&[0, 5, 11], 27, 28),
        _ => (&[0, 10], 11, 12),
    };
    for index in (0..tree.nodes.len()).filter(|index| !skipped.contains(index)) {
        let len = 12 + random(seed) as usize % 90;
        tree.nodes[index] = Some(noise(seed, len));
    }
    if kind == 5 {
        tree.nodes[11] = None;
    } else {
        place(&mut tree, sector, offset, kind == PLAYER_TYPE, position);
    }
    update(object, &tree)
}

struct Crowd {
    sync: Replication,
    world: ScriptWorld,
    seed: u32,
    places: Vec<[f32; 2]>,
    sent: Vec<SentBags>,
    now: u64,
    hash: DefaultHasher,
    bytes: usize,
}

fn object(player: u16, count: u16, index: u16) -> u16 {
    count + (player - 1) * OWNED + index + 1
}

fn kind(index: u16) -> u8 {
    match index {
        0..VEHICLES => 0,
        _ if index < VEHICLES + PEDS => 6,
        _ => 5,
    }
}

impl Crowd {
    fn new(count: u16, spreads: [f32; 2]) -> Self {
        let (mut sync, world) = big_world(count);
        let mut seed = 0x1234_5678;
        let mut places = Vec::new();
        for player in 1..=count {
            let spread = spreads[usize::from(player) % 2];
            let mut axis =
                || (random(&mut seed) % 10_000) as f32 / 10_000.0 * spread - spread / 2.0;
            let position = [axis(), axis()];
            places.push(position);
            let mut records = vec![ClientClone::Timestamp(1)];
            for index in 0..OWNED {
                let id = object(player, count, index);
                records.push(if index < VEHICLES {
                    automobile(id, 0x1234, 7, 0)
                } else {
                    land_entity(id, kind(index), 1)
                });
            }
            sync.handle_clones(player, records, |_| true, 1_000_000);
            let mut records = vec![full_tree(player, PLAYER_TYPE, position, &mut seed)];
            for index in 0..OWNED {
                let id = object(player, count, index);
                let handle = world.entity_for_object(id).unwrap().handle;
                world.resolve_creation(handle, true);
                let mut axis = |value| value + (random(&mut seed) % 400) as f32 - 200.0;
                let position = [axis(position[0]), axis(position[1])];
                records.push(full_tree(id, kind(index), position, &mut seed));
                for key in ["fuel", "plate", "owner"] {
                    let name = format!("entity:{id}");
                    world.set_state_bag(name.as_bytes(), key.as_bytes(), &[0xa2, 65, 66], true);
                }
            }
            sync.handle_clones(player, records, |_| true, 1_000_000);
            for key in 0..10 {
                let name = format!("player:{player}");
                let key = format!("key{key}");
                world.set_state_bag(name.as_bytes(), key.as_bytes(), &[0xa2, 65, 66], true);
            }
        }
        while !world.events().is_empty() {}
        Self {
            sync,
            world,
            seed,
            places,
            sent: (0..count).map(|_| SentBags::default()).collect(),
            now: 1_000_000,
            hash: DefaultHasher::new(),
            bytes: 0,
        }
    }

    fn tick(&mut self, tick: u64) -> [Duration; 4] {
        self.now += TICK;
        let count = self.places.len() as u16;
        let mut packets = Vec::new();
        for player in 1..=count {
            if !(tick + u64::from(player)).is_multiple_of(3) {
                continue;
            }
            let position = &mut self.places[usize::from(player) - 1];
            for axis in position.iter_mut() {
                *axis += (random(&mut self.seed) % 100) as f32 / 100.0 - 0.5;
            }
            let mut tree = SyncTree::empty(&PLAYER_TREE);
            place(&mut tree, 28, 29, true, *position);
            for index in [17, 18, 19] {
                tree.nodes[index] = Some(noise(&mut self.seed, 29));
            }
            let mut records = vec![
                ClientClone::Timestamp(self.now as u32),
                ClientClone::Frame(tick as u32),
                update(player, &tree),
            ];
            for index in 0..OWNED {
                let id = object(player, count, index);
                let moving = index == 0;
                if !moving && !(tick / 3 + u64::from(id)).is_multiple_of(20) {
                    continue;
                }
                let mut tree = SyncTree::empty(entity_schema(kind(index), false).unwrap());
                if moving {
                    place(&mut tree, 16, 17, false, *position);
                }
                tree.nodes[18] = Some(noise(&mut self.seed, 35));
                tree.nodes[19] = Some(noise(&mut self.seed, 36));
                records.push(update(id, &tree));
            }
            packets.push((player, records));
        }
        let mut times = [Duration::ZERO; 4];
        let start = Instant::now();
        for (player, records) in packets {
            let batch = self
                .sync
                .handle_clones(player, records, |_| true, self.now)
                .unwrap();
            codec::encode_acks(batch.frame, &batch.acks, false).hash(&mut self.hash);
        }
        times[0] = start.elapsed();
        if tick.is_multiple_of(5) {
            let player = random(&mut self.seed) as u16 % count + 1;
            for (name, key) in [
                (format!("player:{player}"), "key1"),
                (format!("entity:{}", object(player, count, 0)), "fuel"),
            ] {
                let value = [0xcd, tick as u8, player as u8];
                self.world
                    .set_state_bag(name.as_bytes(), key.as_bytes(), &value, true);
            }
        }
        let start = Instant::now();
        let mut occupied = BTreeSet::new();
        self.sync.process_tick(self.now, None, &mut occupied);
        times[1] = start.elapsed();
        let order: Vec<_> = (1..=count).collect();
        let start = Instant::now();
        let index = self.sync.spatial_index();
        let frames =
            self.sync
                .frames_for_tick(&order, self.now, None, &occupied, index.as_ref(), 1, None);
        times[2] = start.elapsed();
        self.bytes += frames
            .iter()
            .flatten()
            .flatten()
            .map(Vec::len)
            .sum::<usize>();
        frames.hash(&mut self.hash);
        let start = Instant::now();
        let holders = self.sync.bag_holders();
        for (player, sent) in (1..).zip(&mut self.sent) {
            for update in self.sync.state_bag_updates_from(&holders, player, sent) {
                update.payload.hash(&mut self.hash);
                update.mark_sent(sent);
            }
            for change in self.sync.take_slot_events(player) {
                (change.player, change.slot, change.entered).hash(&mut self.hash);
            }
        }
        self.sync.reap_state_bags(self.sent.iter());
        times[3] = start.elapsed();
        for player in 1..=count {
            let removed = self.sync.players[&player]
                .pending_removals
                .iter()
                .filter(|(_, removal)| removal.last_sent.is_some())
                .map(|(&(object_id, uniqifier), _)| Ack::Remove {
                    object_id,
                    uniqifier,
                })
                .collect();
            self.sync
                .handle(player, ClientPacket::Acks(removed), |_| true);
        }
        while !self.world.events().is_empty() {}
        times
    }
}

#[test]
#[ignore = "measures one server tick with many players, run it with --release"]
fn crowd_profile() {
    for (count, (scene, spreads)) in [50, 100, 200].into_iter().flat_map(|count| {
        [
            ("together", [300.0, 300.0]),
            ("mixed", [300.0, 3000.0]),
            ("spread", [6000.0, 6000.0]),
        ]
        .map(|scene| (count, scene))
    }) {
        let mut crowd = Crowd::new(count, spreads);
        let mut samples = vec![Vec::new(); 5];
        for tick in 1..=300 {
            let times = crowd.tick(tick);
            if tick > 100 {
                for (samples, time) in samples.iter_mut().zip(times) {
                    samples.push(time.as_micros());
                }
                samples[4].push(times.iter().sum::<Duration>().as_micros());
            }
        }
        let medians: Vec<_> = samples
            .iter_mut()
            .map(|samples| {
                samples.sort_unstable();
                samples[samples.len() / 2]
            })
            .collect();
        let known: usize = crowd.sync.players.values().map(|p| p.visible.len()).sum();
        println!(
            "CROWD scene={scene} players={count} entities={} known={known} receive_us={} world_us={} frames_us={} bags_us={} total_us={} worst_us={} bytes={} hash={:016x}",
            crowd.sync.entities.len(),
            medians[0],
            medians[1],
            medians[2],
            medians[3],
            medians[4],
            samples[4].last().unwrap(),
            crowd.bytes,
            crowd.hash.finish(),
        );
    }
}
