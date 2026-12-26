mod arq;
mod buckets;
mod fog_of_war;
mod lifecycle;
mod lua_entities;
mod migration;
mod pickups;
mod players;
mod recovery;
mod reordering;
mod seat_conflict;
mod slots;
mod spawns;
mod streaming;
mod trains;
mod trees;

#[test]
#[ignore = "release performance probe"]
fn p2_profile_radius_distribution() {
    let world = ScriptWorld::default();
    for i in 0..1024 {
        let x = (i * 73 % 89) as f32 - 44.;
        let y = (i * 31 % 53) as f32 - 26.;
        world
            .spawn(0xeb70965f, SpawnKind::Automobile, [x, y, 0., 0.], 0)
            .unwrap();
    }
    let models = BTreeSet::new();
    crate::performance::measure("radius_mixed", 101, |i| {
        let origin = [(i % 7) as f32, 0., 0.];
        let hits = world.entities_in_radius(origin, 36., 2, true, &models);
        assert!(hits.len() > 600);
        hits.into_iter().fold(0u64, |sum, handle| {
            sum.wrapping_mul(31).wrapping_add(handle as u64)
        })
    });
}

#[test]
#[ignore = "release performance probe"]
fn p2_profile_replication() {
    use crate::performance::{measure, report};
    use std::sync::atomic::Ordering::Relaxed;
    let (mut sync, world) = big_world(96);
    for id in 1..=96 {
        assert_eq!(world.set_player_bucket(id, i32::from(id % 8)), Some(0));
    }
    let mut holds = Vec::new();
    measure("scope_tick", 41, |step| {
        frames::WORLD_HOLD_NS.store(0, Relaxed);
        let occupied = sync.occupied_vehicles();
        let index = sync.spatial_index();
        let mut bytes = 0;
        for id in 1..=96 {
            let frame = sync
                .frame_for_tick(id, (step * 250) as u64, None, &occupied, index.as_ref())
                .unwrap_or_default();
            bytes += frame
                .iter()
                .map(|fragment| fragment.len() as u64)
                .sum::<u64>();
        }
        if step >= 3 {
            holds.push(frames::WORLD_HOLD_NS.load(Relaxed));
        }
        bytes
    });
    report("world_guard", holds, 0);
    let peers = (1..=96)
        .map(|id| (id, sync.recipient(id, None).focus))
        .collect::<Vec<_>>();
    measure("ownership", 101, |step| {
        (0..100)
            .map(|n| {
                let order = (0..96).map(|i| peers[(i * 37 + n + step) % 96]);
                u64::from(sync.closest_candidate(Some([1., 2., 3.]), order).unwrap())
            })
            .sum()
    });
    let models = BTreeSet::new();
    measure("radius", 101, |_| {
        let values = world.entities_in_radius([0.; 3], 50000., 1, true, &models);
        assert_eq!(values.len(), 96);
        values
            .iter()
            .fold(0u64, |sum, &v| sum.wrapping_mul(31).wrapping_add(v as u64))
    });
    let mut payload = BitOutput::default();
    payload.write(13, 4093);
    for n in 0..4093 {
        payload.write(1, n % 2);
    }
    payload.write(24, 0);
    measure("tree", 101, |_| {
        let tree = SyncTree::new(&PLAYER_TREE, &payload.bytes, false).unwrap();
        crc32fast::hash(&tree.encode(CREATE, false).unwrap()).into()
    });
}

use lz4_flex::block::{compress, decompress};

use super::*;
use crate::server::{
    WorldEvent,
    onesync::{OneSync, codec::BitReader},
};

fn client_create() -> Vec<u8> {
    let mut bits = BitOutput::default();
    bits.write(13, 5);
    bits.write(5, 0b11001);
    bits.write(1, 0);
    bits.write(1, 0);
    for _ in 0..5 {
        bits.write(1, 0);
    }
    bits.write(1, 0);
    bits.write(1, 0);
    bits.write(1, 0);
    bits.write(1, 0);
    bits.write(1, 0);
    bits.bytes
}

fn client_update(orientation: usize) -> Vec<u8> {
    let mut bits = BitOutput::default();
    bits.write(1, 1);
    bits.write(1, 0);
    bits.write(1, 1);
    bits.write(1, 1);
    bits.write(13, 5);
    bits.write(5, orientation);
    for _ in 0..6 {
        bits.write(1, 0);
    }
    bits.bytes
}

fn create(object_id: u16) -> ClientClone {
    ClientClone::Create {
        object_id,
        uniqifier: 14,
        entity_type: PLAYER_TYPE,
        creation_token: 7,
        payload: client_create(),
    }
}

fn frame_records(packet: &[u8]) -> Vec<u8> {
    decompress(&packet[12..], 16_384).unwrap()
}

fn land_entity(object_id: u16, entity_type: u8, mandatory_fields: usize) -> ClientClone {
    let mut input = BitOutput::default();
    for _ in 0..mandatory_fields {
        input.write(13, 5);
        input.write(5, 0b11001);
    }
    input.write(24, 0);
    ClientClone::Create {
        object_id,
        entity_type,
        uniqifier: 14,
        creation_token: 0,
        payload: input.bytes,
    }
}

fn automobile(object_id: u16, model: usize, population: usize, token: u32) -> ClientClone {
    let mut creation = BitOutput::default();
    creation.write(13, 36);
    creation.write(32, model);
    creation.write(4, population);
    creation.write(13, 1);
    creation.write(1, 1);
    creation.write(24, 0);
    ClientClone::Create {
        object_id,
        entity_type: 0,
        uniqifier: 14,
        creation_token: token,
        payload: creation.bytes,
    }
}

fn set_position(tree: &mut SyncTree, sector: usize, offset: usize, x: usize, player: bool) {
    let mut sector_data = BitOutput::default();
    sector_data.write(10, x);
    sector_data.write(10, 512);
    sector_data.write(6, 25);
    tree.nodes[sector] = Some(NodeData {
        bits: sector_data.bytes,
        len: sector_data.offset,
    });
    let mut offset_data = BitOutput::default();
    offset_data.write(24 + usize::from(player), 0);
    offset_data.write(12, 4095);
    tree.nodes[offset] = Some(NodeData {
        bits: offset_data.bytes,
        len: offset_data.offset,
    });
}

fn emit_client_update(
    node: &Node,
    bits: &mut BitOutput,
    nodes: &[Option<NodeData>],
    additional: bool,
) {
    if node.modes & UPDATE == 0 || (node.additional && !additional) {
        return;
    }
    match node.kind {
        NodeKind::Group(children) => {
            if node.gate & UPDATE != 0 {
                bits.write(1, 1);
            }
            for child in children {
                emit_client_update(child, bits, nodes, additional);
            }
        }
        NodeKind::Data(index) => {
            let data = nodes[index].as_ref();
            if node.gate & UPDATE != 0 {
                bits.write(1, usize::from(data.is_some()));
            }
            if let Some(data) = data {
                let mut reader = data.reader();
                bits.write(13, data.len);
                for _ in 0..data.len {
                    bits.write(1, reader.read(1).unwrap());
                }
            }
        }
    }
}

fn ped_health(maximum: Option<usize>, current: usize, armour: usize) -> NodeData {
    ped_health_with_width(maximum, current, armour, 11, 13)
}

fn ped_health_with_width(
    maximum: Option<usize>,
    current: usize,
    armour: usize,
    damage_source: usize,
    width: usize,
) -> NodeData {
    let mut bits = BitOutput::default();
    bits.write(1, 0);
    bits.write(1, usize::from(maximum.is_some()));
    if let Some(maximum) = maximum {
        bits.write(14, maximum);
    }
    bits.write(14, current);
    bits.write(2, 0);
    bits.write(1, 0);
    bits.write(width, armour);
    bits.write(1, 1);
    bits.write(1, 0);
    bits.write(1, 1);
    bits.write(width, damage_source);
    bits.write(32, 0xbaad_cafe);
    NodeData {
        bits: bits.bytes,
        len: bits.offset,
    }
}

fn vehicle_health() -> NodeData {
    let mut bits = BitOutput::default();
    bits.write(4, 0b0011);
    bits.write(19, 0x40000 | 100);
    bits.write(19, 650);
    bits.write(2, 0);
    bits.write(4, 2);
    bits.write(1, 1);
    bits.write(8, 5);
    bits.write(4, 0b1000);
    bits.write(1, 0);
    bits.write(4, 0b0100);
    bits.write(1, 1);
    bits.write(10, 77);
    bits.write(1, 0);
    bits.write(1, 0);
    bits.write(19, 901);
    bits.write(1, 0);
    bits.write(19, 850);
    bits.write(1, 1);
    bits.write(13, 11);
    bits.write(32, 0xbbaa_ddcc);
    bits.write(4, 0);
    bits.write(4, 6);
    bits.write(1, 0);
    NodeData {
        bits: bits.bytes,
        len: bits.offset,
    }
}

fn near_player(sync: &mut Replication, world: &ScriptWorld, player: u16, object: u16) {
    sync.add_peer(player);
    sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
        .unwrap();
    let entity = world.entity_for_object(object).unwrap();
    assert!(world.resolve_creation(entity.handle, true));
    set_position(
        &mut sync.entities.get_mut(&object).unwrap().tree,
        28,
        29,
        512,
        true,
    );
}

fn big_world(count: u16) -> (Replication, ScriptWorld) {
    let world = ScriptWorld::default();
    let mut sync = Replication {
        big: true,
        ..Replication::default()
    };
    sync.set_script_world(world.clone());
    for id in 1..=count {
        sync.names.insert(id, Arc::from(format!("Player {id}")));
        near_player(&mut sync, &world, id, id);
    }
    (sync, world)
}

fn slot_changes(sync: &mut Replication, recipient: u16) -> Vec<(u16, u8, bool)> {
    sync.take_slot_events(recipient)
        .into_iter()
        .map(|event| {
            assert_eq!(event.name.as_ref(), format!("Player {}", event.player));
            (event.player, event.slot, event.entered)
        })
        .collect()
}

fn received(sync: &mut OneSync, frame: u64) -> Vec<WireRecord> {
    sync.frame(2, frame * 60)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum WireRecord {
    Create(u16, u16),
    Update(u16, u16, u64, Vec<u8>),
    Remove(u16, u16),
    Cull(u16, u16),
}

fn outbound_records(packet: &[u8]) -> Vec<WireRecord> {
    let payload = frame_records(packet);
    let mut reader = BitReader::new(&payload);
    let mut records = Vec::new();
    loop {
        match reader.read(3).unwrap() {
            kind @ (1 | 2) => {
                let object = reader.read(13).unwrap() as u16;
                reader.read(16).unwrap();
                if kind == 1 {
                    reader.read(4).unwrap();
                    reader.read(32).unwrap();
                }
                let uniqifier = reader.read(16).unwrap() as u16;
                let dependency = reader.read(64).unwrap();
                reader.read(32).unwrap();
                let length = reader.read(12).unwrap();
                let payload: Vec<_> = (0..length).map(|_| reader.read(8).unwrap() as u8).collect();
                records.push(if kind == 1 {
                    WireRecord::Create(object, uniqifier)
                } else {
                    WireRecord::Update(object, uniqifier, dependency, payload)
                });
            }
            3 => {
                let still_alive = reader.read(1).unwrap() != 0;
                let object = reader.read(13).unwrap() as u16;
                let uniqifier = reader.read(16).unwrap() as u16;
                records.push(if still_alive {
                    WireRecord::Cull(object, uniqifier)
                } else {
                    WireRecord::Remove(object, uniqifier)
                });
            }
            5 => {
                reader.read(64).unwrap();
            }
            7 => return records,
            _ => panic!("unexpected clone record"),
        }
    }
}

fn clone_wire(records: &[ClientClone]) -> Vec<u8> {
    let mut bits = BitOutput::default();
    for record in records {
        let payload = match record {
            ClientClone::Create {
                uniqifier,
                object_id,
                creation_token,
                entity_type,
                payload,
            } => {
                bits.write(3, 1);
                bits.write(16, usize::from(*uniqifier));
                bits.write(13, usize::from(*object_id));
                bits.write(32, *creation_token as usize);
                bits.write(4, usize::from(*entity_type));
                payload
            }
            ClientClone::Sync {
                uniqifier,
                object_id,
                payload,
            } => {
                bits.write(3, 2);
                bits.write(16, usize::from(*uniqifier));
                bits.write(13, usize::from(*object_id));
                payload
            }
            ClientClone::Remove {
                object_id,
                uniqifier,
            } => {
                bits.write(3, 3);
                bits.write(13, usize::from(*object_id));
                bits.write(16, usize::from(*uniqifier));
                continue;
            }
            ClientClone::Frame(value) => {
                bits.write(3, 6);
                bits.write(32, *value as usize);
                continue;
            }
            ClientClone::Timestamp(value) => {
                bits.write(3, 5);
                bits.write(32, *value as usize);
                continue;
            }
            ClientClone::Takeover {
                object_id,
                client_id,
            } => {
                bits.write(3, 4);
                bits.write(16, usize::from(*client_id));
                bits.write(13, usize::from(*object_id));
                continue;
            }
        };
        bits.write(12, payload.len());
        for byte in payload {
            bits.write(8, usize::from(*byte));
        }
    }
    client_wire("netclones", bits)
}

fn client_wire(kind: &str, mut bits: BitOutput) -> Vec<u8> {
    bits.write(3, 7);
    let mut packet = rage_hash(kind.bytes()).to_le_bytes().to_vec();
    packet.extend(compress(&bits.bytes));
    packet
}

fn missing_frames(frame: u64, first: u64, last: u64) -> Vec<u8> {
    let mut packet = rage_hash(b"gameStateNAck".iter().copied())
        .to_le_bytes()
        .to_vec();
    packet.push(9);
    for value in [frame, first, last] {
        packet.extend(value.to_le_bytes());
    }
    packet
}

fn frame_ack(frame: u64, ignored: &[u16], recreate: &[u16]) -> Vec<u8> {
    let mut packet = rage_hash(b"gameStateAck".iter().copied())
        .to_le_bytes()
        .to_vec();
    packet.extend(frame.to_le_bytes());
    packet.push(ignored.len() as u8);
    for id in ignored {
        packet.extend(id.to_le_bytes());
        packet.extend(0_u64.to_le_bytes());
    }
    packet.push(recreate.len() as u8);
    for id in recreate {
        packet.extend(id.to_le_bytes());
    }
    packet
}

fn wire_pair(world: Option<&ScriptWorld>) -> OneSync {
    let mut onesync = OneSync::for_test(2);
    if let Some(world) = world {
        onesync.set_script_world(world.clone());
    }
    for player in [1, 2] {
        onesync.add_peer(player);
        onesync.grant(player, 64);
    }
    onesync
}

fn vehicle_position_update(sector: Option<usize>) -> ClientClone {
    let mut tree = SyncTree::empty(&AUTOMOBILE_TREE);
    set_position(&mut tree, 16, 17, sector.unwrap_or(512), false);
    if sector.is_none() {
        tree.nodes[16] = None;
    }
    let mut bits = BitOutput::default();
    bits.write(1, 1);
    emit_client_update(tree.schema, &mut bits, &tree.nodes, true);
    ClientClone::Sync {
        object_id: 2,
        uniqifier: 14,
        payload: bits.bytes,
    }
}

fn parked_vehicle() -> OneSync {
    let mut sync = wire_pair(None);
    sync.route(
        1,
        &clone_wire(&[
            create(1),
            land_entity(2, 0, 2),
            vehicle_position_update(Some(512)),
        ]),
    )
    .unwrap();
    sync.route(2, &clone_wire(&[create(65)])).unwrap();
    for id in [1, 65] {
        set_position(
            &mut sync.replication.entities.get_mut(&id).unwrap().tree,
            28,
            29,
            512,
            true,
        );
    }
    assert!(received(&mut sync, 1).contains(&WireRecord::Create(2, 14)));
    sync
}

fn scope_events(world: &ScriptWorld) -> Vec<(u16, u16, bool)> {
    world
        .events()
        .iter()
        .filter_map(|event| match *event {
            WorldEvent::Scope {
                observer,
                player,
                entered,
                ..
            } => Some((observer, player, entered)),
            _ => None,
        })
        .collect()
}
