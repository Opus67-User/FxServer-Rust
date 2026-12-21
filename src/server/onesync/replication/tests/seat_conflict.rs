use super::*;

fn update_driver(sync: &mut Replication, peer: u16, object_id: u16, entering: bool) {
    let mut seat = BitOutput::default();
    seat.write(30, usize::from(entering));
    if entering {
        seat.write(13, 11);
        seat.write(1, 1);
        seat.write(5, 1);
    }
    let mut tree = SyncTree::empty(&PLAYER_TREE);
    tree.nodes[4] = Some(NodeData {
        bits: seat.bytes,
        len: seat.offset,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
    sync.handle(
        peer,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();
}

fn move_player(sync: &mut Replication, peer: u16, object_id: u16, sector: usize) {
    let mut movement = SyncTree::empty(&PLAYER_TREE);
    set_position(&mut movement, 28, 29, sector, true);
    let mut packet = BitOutput::default();
    packet.write(1, 1);
    emit_client_update(movement.schema, &mut packet, &movement.nodes, true);
    sync.handle(
        peer,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id,
            uniqifier: 14,
            payload: packet.bytes,
        }]),
        |_| true,
    )
    .unwrap();
}

#[test]
fn staggered_bucket_changes_keep_the_driver_seated() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 20, 2);
    sync.add_peer(10);
    sync.handle(
        10,
        ClientPacket::Clones(vec![automobile(11, 0x1234, 5, 0)]),
        |_| true,
    )
    .unwrap();
    let car = world.entity_for_object(11).unwrap().handle;
    assert!(world.resolve_creation(car, true));
    let driver = world.player_ped(20).unwrap();
    let seated = || {
        (
            world.ped_vehicle(world.entity_for_object(2).unwrap(), false),
            world.seat_ped(world.entity_for_object(11).unwrap(), 1, false),
        )
    };
    update_driver(&mut sync, 20, 2, true);
    assert_eq!(seated(), (Some(car), Some(driver)));

    world.set_player_bucket(20, 7);
    move_player(&mut sync, 20, 2, 514);
    assert_eq!(seated(), (None, None));
    world.set_entity_bucket(car, 7);
    move_player(&mut sync, 20, 2, 515);
    assert_eq!(seated(), (Some(car), Some(driver)));
    assert_eq!(sync.player_vehicle(20), Some(11));
}

#[test]
fn conflicting_driver_claims() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 20, 2);
    near_player(&mut sync, &world, 30, 3);
    sync.add_peer(10);
    sync.handle(
        10,
        ClientPacket::Clones(vec![automobile(11, 0x1234, 5, 0)]),
        |_| true,
    )
    .unwrap();
    let car = world.entity_for_object(11).unwrap().handle;
    assert!(world.resolve_creation(car, true));
    let a = world.player_ped(20).unwrap();
    let b = world.player_ped(30).unwrap();

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("seat_conflict");
    fs::create_dir(&root)?;
    fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        root.join("probe.lua"),
        format!(
            r#"
local driver = GetPedInVehicleSeat({car}, -1)
local vehicles = {{[0] = "-", [{car}] = "car"}}
local drivers = {{[0] = "-", [{a}] = "A", [{b}] = "B"}}
SetConvar("seat_snapshot", drivers[driver] .. "/" .. vehicles[GetVehiclePedIsIn({a}, false)] .. "/" .. vehicles[GetVehiclePedIsIn({b}, false)])
"#
        ),
    )?;
    let mut config = ServerConfig::default();
    config.server_root = temp.path().to_owned();
    config.start_resources.push("seat_conflict".to_owned());
    let catalog = ResourceCatalog::discover(temp.path())?;
    let mut snapshots = Vec::new();
    for (peer, object_id, entering) in [(20, 2, true), (30, 3, true), (20, 2, false)] {
        if peer == 30 {
            assert_eq!(world.set_player_bucket(30, 7), Some(0));
            update_driver(&mut sync, 30, 3, true);
            assert_eq!(sync.player_vehicle(20), Some(11));
            assert_eq!(sync.player_vehicle(30), Some(11));
            let other = world.entity_for_object(3).unwrap();
            assert_eq!(world.ped_vehicle(other, false), None);
            assert_eq!(world.ped_vehicle(other, true), None);
            assert_eq!(
                world.seat_ped(world.entity_for_object(11).unwrap(), 1, false),
                Some(a)
            );
            assert_eq!(world.set_player_bucket(30, 0), Some(7));
        }
        update_driver(&mut sync, peer, object_id, entering);
        if peer == 30 {
            assert_eq!(sync.player_vehicle(20), None);
            assert_eq!(sync.player_vehicle(30), Some(11));
            let first = world.entity_for_object(2).unwrap();
            assert_eq!(world.ped_vehicle(first, true), Some(car));
            assert_eq!(
                world.seat_ped(world.entity_for_object(11).unwrap(), 1, true),
                Some(b)
            );
            move_player(&mut sync, 20, 2, 514);
            assert_eq!(sync.player_vehicle(20), None);
            assert_eq!(sync.player_vehicle(30), Some(11));
        }
        let state = StartupState::new(&config);
        let _scripts = ScriptRuntime::start_with_state(
            &catalog,
            &config,
            state.clone(),
            None,
            None,
            Some(world.clone()),
        )?;
        snapshots.push(StartupState::read(&state).text_convar("seat_snapshot"));
    }
    assert_eq!(snapshots, ["A/car/-", "B/-/car", "B/-/car"]);
    Ok(())
}
