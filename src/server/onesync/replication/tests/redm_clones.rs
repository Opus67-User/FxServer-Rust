use super::*;
use crate::{
    config::{ServerConfig, StartupState},
    server::onesync::codec::{self, Dictionary},
};

const HORSE: u8 = 21;
const DRAFT_VEHICLE: u8 = 15;

struct Values(Vec<(&'static str, BitOutput)>);

fn bits(fields: &[(usize, usize)]) -> BitOutput {
    let mut output = BitOutput::default();
    for &(width, value) in fields {
        output.write(width, value);
    }
    output
}

impl Values {
    fn write(&self, tree: &redm::Tree, node: &Node, output: &mut BitOutput, mode: u8) {
        if node.modes & mode == 0 || (node.additional && mode == CREATE) {
            return;
        }
        match node.kind {
            NodeKind::Group(children) => {
                if node.gate & mode != 0 {
                    output.write(1, 1);
                }
                for child in children {
                    self.write(tree, child, output, mode);
                }
            }
            NodeKind::Data(index) => {
                let value = self
                    .0
                    .iter()
                    .find(|(name, _)| tree.index(name) == Some(index))
                    .map(|(_, value)| value);
                if node.gate & mode != 0 {
                    output.write(1, usize::from(value.is_some()));
                    if value.is_none() {
                        return;
                    }
                }
                let empty = BitOutput::default();
                let value = value.unwrap_or(&empty);
                output.write(13, value.offset);
                let mut reader = Bits::new(&value.bytes);
                output.copy_from(&mut reader, value.offset).unwrap();
            }
        }
    }

    fn create(&self, entity_type: u8) -> Vec<u8> {
        let tree = redm::tree(entity_type).unwrap();
        let mut output = bits(&[(1, 0)]);
        self.write(tree, tree.root(), &mut output, CREATE);
        output.bytes
    }

    fn update(&self, entity_type: u8) -> Vec<u8> {
        let tree = redm::tree(entity_type).unwrap();
        let mut output = bits(&[(1, 1), (1, 0)]);
        self.write(tree, tree.root(), &mut output, UPDATE);
        output.bytes
    }
}

fn at(x: usize, offsets: &'static str) -> Vec<(&'static str, BitOutput)> {
    vec![
        ("Sector", bits(&[(10, x), (10, 512), (6, 25)])),
        (offsets, bits(&[(12, 0), (12, 4095), (12, 0)])),
    ]
}

fn player(x: usize) -> Values {
    let mut values = at(x, "PlayerSectorPos");
    values.push(("PlayerCreation", bits(&[(5, 1)])));
    values.push(("PlayerAppearance", bits(&[(32, 0xf5c1_611e)])));
    Values(values)
}

fn horse(x: usize) -> Values {
    let mut values = at(x, "PedSectorPosMap");
    values.push((
        "AnimalCreation",
        bits(&[(4, 7), (32, 0x1234_5678), (16, 9), (1, 1)]),
    ));
    values.push(("PedOrientation", bits(&[(1, 1), (7, 64), (8, 0)])));
    Values(values)
}

fn clone(object_id: u16, entity_type: u8, payload: Vec<u8>) -> ClientClone {
    ClientClone::Create {
        object_id,
        uniqifier: 14,
        entity_type,
        creation_token: 0,
        payload,
    }
}

fn sync(object_id: u16, payload: Vec<u8>) -> ClientPacket {
    ClientPacket::Clones(vec![ClientClone::Sync {
        object_id,
        uniqifier: 14,
        payload,
    }])
}

fn session() -> (Replication, ScriptWorld, crate::config::SharedStartupState) {
    let config: ServerConfig = toml::from_str("[convars]\ngamename = 'rdr3'").unwrap();
    let state = StartupState::new(&config);
    let world = OneSync::for_test_with_state(4, false, state.clone()).create_script_world();
    let mut replication = Replication::new(false);
    replication.redm = true;
    replication.big = true;
    replication.set_script_world(world.clone());
    (replication, world, state)
}

fn join(replication: &mut Replication, id: u16, object: u16, x: usize) {
    replication.add_peer(id);
    replication.names.insert(id, "Rider".into());
    let created = replication.handle(
        id,
        ClientPacket::Clones(vec![clone(
            object,
            PLAYER_TYPE,
            player(x).create(PLAYER_TYPE),
        )]),
        |_| true,
    );
    assert!(created.is_some());
    assert_eq!(replication.players[&id].entity_id, Some(object));
}

#[test]
fn every_tree_survives_the_way_from_client_to_client() {
    for entity_type in (0..=30).filter(|&kind| redm::tree(kind).is_some()) {
        let tree = redm::tree(entity_type).unwrap();
        assert!(tree.node_count() <= 64);
        let mut client = BitOutput::default();
        client.write(1, 0);
        let mut expected = bits(&[(1, 0)]);
        fn fill(node: &Node, client: &mut BitOutput, server: &mut BitOutput) {
            if node.modes & CREATE == 0 || node.additional {
                return;
            }
            if node.gate & CREATE != 0 {
                client.write(1, 1);
                server.write(1, 1);
            }
            match node.kind {
                NodeKind::Group(children) => children
                    .iter()
                    .for_each(|child| fill(child, client, server)),
                NodeKind::Data(index) => {
                    client.write(13, 9);
                    for output in [client, server] {
                        output.write(9, 256 + index);
                    }
                }
            }
        }
        fill(tree.root(), &mut client, &mut expected);
        let schema = entity_schema(entity_type, true).unwrap();
        let stored = SyncTree::new(schema, &client.bytes, false).unwrap();
        let sent = stored.encode(CREATE, false).unwrap_or(vec![0]);
        assert_eq!(sent, expected.bytes, "type {entity_type}");
    }
    assert_eq!(
        (0..=30).filter(|&kind| redm::tree(kind).is_some()).count(),
        30
    );
}

#[test]
fn horses_and_riders_reach_the_other_player() {
    let (mut replication, world, _) = session();
    join(&mut replication, 1, 11, 512);
    join(&mut replication, 2, 12, 513);
    replication
        .handle(
            1,
            ClientPacket::Clones(vec![clone(20, HORSE, horse(512).create(HORSE))]),
            |_| true,
        )
        .unwrap();
    let mount = world.entity_for_object(20).unwrap();
    assert_eq!(
        (mount.kind, mount.wire_type, mount.model),
        (1, 21, 0x1234_5678)
    );
    assert_eq!(mount.rotation[2].round(), -181.0);

    let mut rider = player(512);
    rider.0.push((
        "PedVehicle",
        bits(&[(1, 0), (1, 1), (1, 1), (13, 20), (5, 1)]),
    ));
    replication
        .handle(1, sync(11, rider.update(PLAYER_TYPE)), |_| true)
        .unwrap();
    let ped = world.entity_for_object(11).unwrap();
    assert_eq!(world.mount(ped), Some(mount.handle));
    assert_eq!(ped.mount_seat(), Some(-1));
    assert_eq!(world.ped_vehicle(ped, false), None);
    assert_eq!(
        world.entity_coordinates(ped.handle),
        Some([0.0, 54.0, 25.0])
    );

    for object in [11, 12, 20] {
        let handle = world.entity_for_object(object).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
    }
    let packets = replication.frame(2, 1_000).unwrap();
    let records = frame_records(&packets[0]);
    let mut reader = BitReader::new(&records);
    assert_eq!(reader.read(3), Some(5));
    reader.read(64);
    let mut seen = Vec::new();
    while let Some(kind @ (1 | 2)) = reader.read(3) {
        let id = reader.read(13).unwrap();
        let owner = reader.read(16).unwrap();
        if kind == 1 {
            seen.push((id, owner, reader.read(5).unwrap()));
            reader.read(32).unwrap();
        }
        reader.read(16).unwrap();
        reader.read(64).unwrap();
        reader.read(32).unwrap();
        for _ in 0..reader.read(12).unwrap() {
            reader.read(8).unwrap();
        }
    }
    assert!(seen.contains(&(20, 1, 21)));
    assert!(seen.contains(&(11, 1, 12)));
    let slots = replication.take_slot_events(2);
    assert_eq!(slots.len(), 1);
    assert_eq!((slots[0].player, slots[0].slot), (1, 30));
}

#[test]
fn passengers_of_a_wagon_are_in_its_seats() {
    let (mut replication, world, _) = session();
    join(&mut replication, 1, 11, 512);
    let mut wagon = at(512, "SectorPosition");
    wagon.push(("VehicleCreation", bits(&[(32, 77), (4, 7)])));
    wagon.push((
        "EntityOrientation",
        bits(&[(9, 0), (9, 0), (1, 0), (8, 64), (35, 0)]),
    ));
    let payload = Values(wagon).create(DRAFT_VEHICLE);
    replication
        .handle(
            1,
            ClientPacket::Clones(vec![clone(30, DRAFT_VEHICLE, payload)]),
            |_| true,
        )
        .unwrap();
    let vehicle = world.entity_for_object(30).unwrap();
    assert_eq!(
        (vehicle.kind, vehicle.wire_type, vehicle.model),
        (2, 15, 77)
    );
    assert_eq!(vehicle.rotation[2].round(), 57.0);
    let mut driver = player(512);
    driver.0.push((
        "PedVehicle",
        bits(&[(1, 1), (1, 1), (13, 30), (1, 0), (5, 1)]),
    ));
    replication
        .handle(1, sync(11, driver.update(PLAYER_TYPE)), |_| true)
        .unwrap();
    let ped = world.entity_for_object(11).unwrap();
    assert_eq!(world.ped_vehicle(ped, false), Some(vehicle.handle));
    assert_eq!(world.seat_ped(vehicle, 1, false), Some(ped.handle));
    assert_eq!(world.mount(ped), None);
}

#[test]
fn damaged_trees_never_enter_the_world() {
    let (mut replication, world, _) = session();
    join(&mut replication, 1, 11, 512);
    let complete = horse(512).create(HORSE);
    for length in 0..complete.len() {
        let packet = ClientPacket::Clones(vec![clone(40, HORSE, complete[..length].to_vec())]);
        replication.handle(1, packet, |_| true).unwrap();
        if let Some(entity) = world.entity_for_object(40) {
            assert_eq!(entity.kind, 1);
            replication.remove_entity(40, None);
        }
    }
    for entity_type in [31, u8::MAX] {
        let packet = ClientPacket::Clones(vec![clone(41, entity_type, complete.clone())]);
        replication.handle(1, packet, |_| true).unwrap();
        assert!(world.entity_for_object(41).is_none());
    }
}

#[test]
fn wire_numbers_of_both_games_stay_apart() {
    let mut fields = vec![
        (3, 1),
        (16, 14),
        (13, 20),
        (32, 0),
        (5, 21),
        (12, 1),
        (8, 0),
    ];
    let packet = codec::encode_test_clone_bits(&fields);
    let decode = |packet: &[u8], redm| {
        let decoded = codec::decode_client(packet, false, redm, &Dictionary::for_test());
        match decoded {
            Some(ClientPacket::Clones(records)) => match records[0] {
                ClientClone::Create { entity_type, .. } => Some(entity_type),
                _ => None,
            },
            _ => None,
        }
    };
    assert_eq!(decode(&packet, true), Some(HORSE));
    fields[4] = (5, 12);
    assert_eq!(
        decode(&codec::encode_test_clone_bits(&fields), true),
        Some(PLAYER_TYPE)
    );
    fields[4] = (5, 31);
    assert_eq!(
        decode(&codec::encode_test_clone_bits(&fields), true),
        Some(u8::MAX)
    );
}
