use std::fs;

use super::{super::rdr3, *};
use crate::{
    config::{ServerConfig, SharedStartupState},
    resources::ResourceCatalog,
    scripting::ScriptRuntime,
    server::onesync::{GameEvent, codec::encode_test_clone_bits},
};

const HORSE_MODEL: usize = 0x2c6d_1a5e;
const PLAYER_MODEL: usize = 0xf5c1_611e;

fn redm() -> (ServerConfig, SharedStartupState) {
    let config: ServerConfig = toml::from_str("[convars]\ngamename = 'rdr3'").unwrap();
    let state = StartupState::new(&config);
    (config, state)
}

fn data(fields: &[(usize, usize)]) -> NodeData {
    let mut bits = BitOutput::default();
    for &(width, value) in fields {
        bits.write(width, value);
    }
    NodeData {
        bits: bits.bytes,
        len: bits.offset,
    }
}

fn write_tree(
    node: &Node,
    mode: u8,
    bits: &mut Vec<(usize, u64)>,
    nodes: &[(usize, NodeData)],
    additional: bool,
) {
    if node.modes & mode == 0 || node.additional && !additional {
        return;
    }
    match node.kind {
        NodeKind::Group(children) => {
            if node.gate & mode != 0 {
                bits.push((1, 1));
            }
            for child in children {
                write_tree(child, mode, bits, nodes, additional);
            }
        }
        NodeKind::Data(index) => {
            let data = nodes.iter().find(|(node, _)| *node == index);
            if node.gate & mode != 0 {
                bits.push((1, u64::from(data.is_some())));
                if data.is_none() {
                    return;
                }
            }
            bits.push((13, data.map_or(0, |(_, data)| data.len as u64)));
            if let Some((_, data)) = data {
                let mut reader = data.reader();
                bits.extend((0..data.len).map(|_| (1, reader.read(1).unwrap() as u64)));
            }
        }
    }
}

fn clone_packet(
    wire_type: Option<u8>,
    object: u16,
    entity_type: u8,
    nodes: &[(usize, NodeData)],
) -> Vec<u8> {
    let mut payload = Vec::new();
    let mode = if wire_type.is_some() {
        CREATE
    } else {
        payload.push((1, 1));
        UPDATE
    };
    write_tree(
        entity_schema(entity_type, WireFormat::Rdr3).unwrap(),
        mode,
        &mut payload,
        nodes,
        mode == UPDATE,
    );
    let width: usize = payload.iter().map(|(width, _)| width).sum();
    let padding = width.next_multiple_of(8) - width;
    let mut fields = vec![
        (3, if wire_type.is_some() { 1 } else { 2 }),
        (16, 14),
        (13, u64::from(object)),
    ];
    if let Some(wire_type) = wire_type {
        fields.extend([(32, 0), (5, u64::from(wire_type))]);
    }
    fields.push((12, ((width + padding) / 8) as u64));
    fields.extend(payload);
    fields.push((padding, 0));
    encode_test_clone_bits(&fields)
}

pub(in crate::server) fn redm_player_packet(object: u16) -> Vec<u8> {
    clone_packet(Some(12), object, PLAYER_TYPE, &player_nodes(512))
}

fn receive(sync: &mut OneSync, player: u16, packet: &[u8]) {
    let object_owner = |_| true;
    let packet = codec::decode_client(packet, sync.format, &sync.dictionary).unwrap();
    sync.replication
        .handle(player, packet, object_owner)
        .unwrap();
}

fn position(sector_x: usize) -> [(usize, NodeData); 2] {
    [
        (rdr3::SECTOR, data(&[(10, sector_x), (10, 512), (6, 25)])),
        (rdr3::OFFSET, data(&[(12, 4095), (12, 0), (12, 0)])),
    ]
}

fn riding(vehicle: Option<(usize, bool)>, horse: Option<(usize, bool)>, seat: usize) -> NodeData {
    let mut fields = Vec::new();
    for carrier in [vehicle, horse] {
        fields.push((1, usize::from(carrier.is_some())));
        if let Some((id, active)) = carrier {
            fields.extend([(1, usize::from(active)), (13, id)]);
        }
    }
    if [vehicle, horse].into_iter().flatten().any(|(_, on)| on) {
        fields.push((5, seat));
    }
    data(&fields)
}

fn player_nodes(sector_x: usize) -> Vec<(usize, NodeData)> {
    let mut nodes = vec![
        (rdr3::CREATION, data(&[(8, 1)])),
        (rdr3::PLAYER_APPEARANCE, data(&[(32, PLAYER_MODEL)])),
    ];
    nodes.extend(position(sector_x));
    nodes
}

fn redm_server(players: u16) -> (OneSync, ScriptWorld) {
    let (_, state) = redm();
    let mut sync = OneSync::for_test_with_state(players, true, state);
    sync.enable_big_for_test();
    let world = sync.create_script_world();
    for player in 1..=players {
        sync.set_player_name(player, &format!("Player {player}"));
        sync.add_peer(player);
        receive(
            &mut sync,
            player,
            &clone_packet(Some(12), player, PLAYER_TYPE, &player_nodes(512)),
        );
        let entity = world.entity_for_object(player).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
    }
    (sync, world)
}

fn created_types(packets: &[Vec<u8>]) -> Vec<(u16, u8)> {
    let mut created = Vec::new();
    for packet in packets {
        let records = frame_records(packet);
        let mut bits = BitReader::new(&records);
        loop {
            match bits.read(3).unwrap() {
                1 => {
                    let object = bits.read(13).unwrap() as u16;
                    bits.read(16).unwrap();
                    created.push((object, bits.read(5).unwrap() as u8));
                    for width in [32, 16, 64, 32] {
                        bits.read(width).unwrap();
                    }
                }
                2 => {
                    for width in [13, 16, 16, 64, 32] {
                        bits.read(width).unwrap();
                    }
                }
                3 => {
                    bits.read(30).unwrap();
                    continue;
                }
                5 => {
                    bits.read(64).unwrap();
                    continue;
                }
                7 => break,
                other => panic!("unexpected record {other}"),
            }
            for _ in 0..bits.read(12).unwrap() {
                bits.read(8).unwrap();
            }
        }
    }
    created
}

#[test]
fn redm_horses_reach_other_players_with_their_rider() -> anyhow::Result<()> {
    let (mut sync, world) = redm_server(2);
    let mut horse = vec![(
        rdr3::CREATION,
        data(&[(4, 7), (32, HORSE_MODEL), (16, 9), (1, 1)]),
    )];
    horse.extend(position(513));
    receive(&mut sync, 1, &clone_packet(Some(21), 40, 21, &horse));
    let horse = world.entity_for_object(40).unwrap();
    assert!(world.resolve_creation(horse.handle, true));
    assert_eq!((horse.kind, horse.population), (1, 7));
    assert_eq!(horse.model, HORSE_MODEL as u32);
    assert_eq!(
        world.entity_coordinates(horse.handle),
        Some([108.0, 0.0, 25.0])
    );

    receive(
        &mut sync,
        1,
        &clone_packet(
            None,
            1,
            PLAYER_TYPE,
            &[
                (rdr3::PED_VEHICLE, riding(None, Some((40, true)), 1)),
                (rdr3::ORIENTATION, data(&[(8, 0), (8, 0)])),
            ],
        ),
    );
    let packets = sync.frame(2, 60).unwrap();
    let mut created = created_types(&packets);
    created.sort_unstable();
    assert_eq!(created, [(1, 12), (40, 21)]);
    let ped = world.player_ped(1).unwrap();

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("mount_probe");
    fs::create_dir(&root)?;
    fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'common'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        root.join("probe.lua"),
        format!(
            r#"
local ped, horse = {ped}, {horse}
assert(GetMount(ped) == horse)
assert(Citizen.InvokeNative(0xdd31ec4e, ped, Citizen.ResultAsInteger()) == horse)
assert(IsPedOnMount(ped) == 1)
assert(not IsPedInAnyVehicle(ped))
assert(GetVehiclePedIsIn(ped, false) == 0)
assert(GetSeatPedIsUsing(ped) == -1)
assert(GetMount(horse) == 0 and not IsPedOnMount(horse))
assert(GetEntityType(horse) == 1)
assert(GetNetTypeFromEntity(horse) == 21)
assert(GetNetTypeFromEntity(ped) == 12)
assert(GetEntityModel(ped) & 0xffffffff == {PLAYER_MODEL})
assert(CreateVehicleServerSetter(1, 'automobile', 0.0, 0.0, 0.0, 0.0) == 0)
SetConvar('mount_result', 'verified')
"#,
            horse = horse.handle
        ),
    )?;
    let (mut config, _) = redm();
    config.server_root = temp.path().to_owned();
    config.start_resources.push("mount_probe".to_owned());
    let state = StartupState::new(&config);
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(temp.path())?,
        &config,
        state.clone(),
        None,
        None,
        Some(world.clone()),
    )?;
    assert_eq!(
        StartupState::read(&state).text_convar("mount_result"),
        "verified"
    );

    receive(
        &mut sync,
        1,
        &clone_packet(
            None,
            1,
            PLAYER_TYPE,
            &[(rdr3::PED_VEHICLE, riding(None, Some((40, false)), 0))],
        ),
    );
    let ped = world.entity_for_handle(ped).unwrap();
    assert!(!ped.mounted());
    assert_eq!(world.mount(ped), None);
    Ok(())
}

#[test]
fn redm_attached_prop_sets_follow_their_parent() {
    let (mut sync, world) = redm_server(1);
    let mut wagon = vec![(rdr3::CREATION, data(&[(32, 0x1234), (4, 7)]))];
    wagon.extend(position(513));
    receive(&mut sync, 1, &clone_packet(Some(15), 41, 15, &wagon));
    let prop_set = |parent| {
        vec![(
            rdr3::CREATION,
            data(&[
                (32, 5),
                (1, 0),
                (1, 0),
                (31, 1 << 20),
                (31, 0),
                (31, ((1 << 31) - 1) / 4416 * 1702),
                (4, 0),
                (31, 0),
                (31, 0),
                (3, 0),
                (1, 0),
                (1, 1),
                (13, parent),
                (32, 0x1234),
                (1, 0),
            ]),
        )]
    };
    for (object, parent) in [(42, 41), (43, 42), (44, 99)] {
        receive(
            &mut sync,
            1,
            &clone_packet(Some(17), object, 17, &prop_set(parent)),
        );
        let handle = world.entity_for_object(object).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
    }
    let handle = |object| world.entity_for_object(object).unwrap().handle;
    let attached = handle(42);
    let check = |expected: [f32; 3]| {
        let actual = world.entity_coordinates(attached).unwrap();
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.01, "{actual} {expected}");
        }
    };
    check([135.0, 0.0, 27.0]);
    for object in [43, 44] {
        assert_eq!(
            world.entity_coordinates(handle(object)),
            Some([0.0, 0.0, -1700.0])
        );
    }

    receive(&mut sync, 1, &clone_packet(None, 41, 15, &position(514)));
    check([189.0, 0.0, 27.0]);
    let samples = world.colshape_samples();
    let (_, _, sample) = samples.iter().find(|sample| sample.0 == attached).unwrap();
    assert_eq!(Some(*sample), world.entity_coordinates(attached));
}

#[test]
fn redm_wagon_removal_frees_the_seat_and_keeps_the_rest_of_the_node() {
    let (mut sync, world) = redm_server(1);
    let mut wagon = vec![(rdr3::CREATION, data(&[(32, 0x1234), (4, 7)]))];
    wagon.extend(position(512));
    receive(&mut sync, 1, &clone_packet(Some(15), 41, 15, &wagon));
    let wagon = world.entity_for_object(41).unwrap();
    assert!(world.resolve_creation(wagon.handle, true));
    assert_eq!((wagon.kind, wagon.model, wagon.population), (2, 0x1234, 7));

    let mut seat = riding(Some((41, true)), Some((40, false)), 2);
    let mut bits = BitOutput::default();
    let len = seat.len;
    bits.copy_from(&mut seat.reader(), len).unwrap();
    bits.write(6, 0b10_1101);
    seat = NodeData {
        len: bits.offset,
        bits: bits.bytes,
    };
    receive(
        &mut sync,
        1,
        &clone_packet(None, 1, PLAYER_TYPE, &[(rdr3::PED_VEHICLE, seat)]),
    );
    let ped = world.entity_for_object(1).unwrap();
    assert_eq!(world.ped_vehicle(ped, false), Some(wagon.handle));
    assert_eq!(world.seat_ped(wagon, 2, false), Some(ped.handle));
    assert_eq!(sync.replication.player_vehicle(1), Some(41));

    sync.replication.remove_entity(41, None);
    let ped = world.entity_for_object(1).unwrap();
    assert_eq!(world.ped_vehicle(ped, false), None);
    let mut node = sync.replication.entities[&1].tree.nodes[rdr3::PED_VEHICLE]
        .as_ref()
        .unwrap()
        .reader();
    assert_eq!(node.read(16), Some(1 << 14 | 40));
    assert_eq!(node.read(6), Some(0b10_1101));
    assert_eq!(node.remaining(), 0);
}

#[test]
fn redm_players_use_slots_from_30_without_the_reserved_ones() {
    let (mut sync, _) = redm_server(34);
    assert_eq!(sync.local_slot(2048), 16);
    let mut slots = Vec::new();
    for frame in 1..=6 {
        sync.frame(1, frame * 60).unwrap();
        slots.extend(slot_changes(&mut sync.replication, 1).into_iter().map(
            |(_, slot, entered)| {
                assert!(entered);
                slot
            },
        ));
    }
    let expected: Vec<u8> = (0..=30).rev().filter(|&slot| slot != 16).collect();
    assert_eq!(slots, expected);
}

#[test]
fn redm_entities_decode_their_positions() {
    let parent = SyncTree {
        format: WireFormat::Rdr3,
        nodes: vec![None; rdr3::NODE_COUNT].into_boxed_slice(),
        ..SyncTree::empty(entity_schema(5, WireFormat::Rdr3).unwrap())
    };
    let tree = |nodes: Vec<(usize, NodeData)>| {
        let mut tree = SyncTree {
            nodes: parent.nodes.clone(),
            ..SyncTree::empty(parent.schema)
        };
        tree.format = WireFormat::Rdr3;
        for (index, data) in nodes {
            tree.nodes[index] = Some(data);
        }
        tree
    };
    let half = (1 << 30) - 1;
    let door = data(&[(31, half), (31, 1 << 30 | half), (31, 0), (32, 5)]);
    assert_eq!(
        tree(vec![(rdr3::CREATION, door)]).rdr3_position(3),
        Some([27_648.0, -27_648.0, -1700.0])
    );
    let precise = tree(vec![
        (rdr3::SECTOR, data(&[(10, 512), (10, 511), (6, 25)])),
        (
            rdr3::OFFSET,
            data(&[(1, 1), (20, (1 << 20) - 1), (20, 0), (20, 0)]),
        ),
    ]);
    assert_eq!(precise.rdr3_position(5), Some([54.0, -54.0, 25.0]));
    let projectile = data(&[
        (1, 0),
        (10, 513),
        (10, 512),
        (6, 25),
        (20, 0),
        (20, 0),
        (20, 0),
    ]);
    assert_eq!(
        tree(vec![(rdr3::SECTOR, projectile)]).rdr3_position(23),
        Some([54.0, 0.0, 25.0])
    );
    let attached = data(&[
        (32, 5),
        (1, 0),
        (1, 1),
        (4, 0),
        (31, 0),
        (31, 0),
        (4, 0),
        (1, 1),
        (13, 40),
        (32, 5),
    ]);
    assert_eq!(
        tree(vec![(rdr3::CREATION, attached)]).parent_offset(),
        Some((40, [0.0; 3]))
    );
}

#[test]
fn redm_rejects_fivem_only_types_and_relays_events_by_name() {
    let (mut sync, _) = redm_server(1);
    assert!(entity_schema(14, WireFormat::Standard).is_none());
    assert!(entity_schema(15, WireFormat::Standard).is_none());

    let body = |name: &str| {
        let mut body = vec![1, 2, 0];
        body.extend(crate::hash::rage_hash(name.bytes()).to_le_bytes());
        body.extend([0; 3]);
        body
    };
    for (name, callback) in [
        ("NETWORK_START_LOOT_EVENT", None),
        ("NETWORK_END_LOOT_EVENT", Some(b"endLootEvent".as_slice())),
        ("EXPLOSION_EVENT", Some(b"explosionEvent")),
    ] {
        let body = body(name);
        let event = GameEvent::read(&body, WireFormat::Rdr3, 1491).unwrap();
        assert_eq!((event.name, event.target_ids()), (name, vec![2]));
        assert_eq!(event.lua_callback(1).map(|(name, _)| name), callback);
    }
    for name in ["BLOW_UP_VEHICLE_EVENT", "GIVE_WEAPON_EVENT"] {
        assert!(GameEvent::read(&body(name), WireFormat::Rdr3, 1491).is_none());
    }

    sync.receive_array_update(1, &[16, 143, 1, 1, 0, 9]);
    assert!(sync.arrays.has_elements());
}

#[test]
fn redm_damage_without_an_entity_names_the_targeted_players() {
    let (mut sync, _) = redm_server(3);
    for player in 1..=3 {
        sync.frame(player, 60).unwrap();
    }
    let mut body = vec![2, 3, 0, 2, 0];
    body.extend(crate::hash::rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
    body.extend([1, 0, 0, 0b1100_0000]);
    body.extend([0; 40]);
    let event = sync.read_game_event(1, &body).unwrap();
    assert!(sync.can_route_game_event(1, 2, &event, None));
    let (name, data) = event.lua_callback(1).unwrap();
    assert_eq!(name, b"weaponDamageEvent");
    let (sender, damage): (String, serde_json::Value) = rmp_serde::from_slice(&data).unwrap();
    assert_eq!(sender, "1");
    assert_eq!(damage["damageType"], 3);
    assert_eq!(damage["hitGlobalId"], 3);
    assert_eq!(damage["hitGlobalIds"], serde_json::json!([3, 2]));
}

#[test]
fn redm_arrays_ignore_fivem_handlers_and_out_of_range_elements() {
    let (mut sync, _) = redm_server(1);
    sync.receive_array_update(1, &[4, 0, 0, 1, 0, 9]);
    sync.receive_array_update(1, &[16, 144, 1, 1, 0, 9]);
    assert!(!sync.arrays.has_elements());
}
