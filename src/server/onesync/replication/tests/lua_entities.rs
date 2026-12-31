use super::*;

#[test]
fn radius_query_excludes_boundary_and_orders_ties_by_creation() {
    let world = ScriptWorld::default();
    let spawn = |x| {
        world
            .spawn(0xeb70965f, SpawnKind::Automobile, [x, 0., 0., 0.], 0)
            .unwrap()
    };
    let first = spawn(-3.);
    let second = spawn(3.);
    let near = spawn(1.);
    let _boundary = spawn(4.);
    let query = |sorted| world.entities_in_radius([0.; 3], 4., 2, sorted, &BTreeSet::new());
    assert_eq!(query(false), [first, second, near]);
    assert_eq!(query(true), [near, first, second]);
}

#[test]
fn matches_stock_entity_radius_queries_through_lua() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("radius_probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        probe.join("probe.lua"),
        include_str!("../../../../../tests/fixtures/entity-radius-query/probe.lua"),
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("radius_probe".to_owned());
    let state = StartupState::new(&config);
    let world = OneSync::for_test(1).create_script_world();
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        state.clone(),
        None,
        None,
        Some(world),
    )?;
    let stock = include_str!("../../../../../tests/fixtures/entity-radius-query/stock.log");
    let expected: Vec<_> = stock
        .lines()
        .take_while(|row| !row.starts_with("RADIUS|deleted|"))
        .collect();
    let startup = StartupState::read(&state).text_convar("entity_radius_rows");
    assert_eq!(startup.lines().collect::<Vec<_>>(), expected);
    Ok(())
}

#[test]
fn ped_vehicle_natives_follow_seat_updates() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    for (player, clone) in [(20, create(2)), (10, automobile(11, 0x1234, 5, 0))] {
        sync.handle(player, ClientPacket::Clones(vec![clone]), |_| true)
            .unwrap();
        let events = world.events();
        let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
            panic!("expected entity creation");
        };
        assert!(world.resolve_creation(*handle, true));
    }

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("seat_probe");
    fs::create_dir(&root)?;
    fs::write(
        root.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    let ped = world.entity_for_object(2).unwrap().handle;
    let vehicle = world.entity_for_object(11).unwrap().handle;
    let mut config = ServerConfig::default();
    config.server_root = temp.path().to_owned();
    config.start_resources.push("seat_probe".to_owned());

    for (seat, result, occupied) in [(Some(1), -1, "1"), (Some(5), 3, "1"), (None, -3, "false")] {
        let mut state = BitOutput::default();
        state.write(29, 0);
        state.write(1, usize::from(seat.is_some()));
        if let Some(seat) = seat {
            state.write(13, 11);
            state.write(1, 1);
            state.write(5, seat);
        }
        let mut tree = SyncTree::empty(&PLAYER_TREE);
        tree.nodes[4] = Some(NodeData {
            bits: state.bytes,
            len: state.offset,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 2,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();

        fs::write(
            root.join("probe.lua"),
            format!(
                r#"
assert(GetSeatPedIsUsing({ped}) == {result})
assert(Citizen.InvokeNative(0x57b78c17, {ped}) == {result})
assert(IsPedInAnyVehicle({ped}) == {occupied})
assert(Citizen.InvokeNative(0x3b0171ee, {ped}) == {occupied})
assert(IsPedInVehicle({ped}, {vehicle}) == {occupied})
assert(Citizen.InvokeNative(0x7da6bc83, {ped}, {vehicle}) == {occupied})
assert(IsPedInVehicle({ped}, 0) == false)
assert(IsPedInVehicle({ped}, 2000000111) == false)
SetConvar("seat_result", "verified")
"#
            ),
        )?;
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
            StartupState::read(&state).text_convar("seat_result"),
            "verified"
        );
    }
    Ok(())
}

#[test]
fn exposes_replicated_peds_and_vehicles_through_lua_entity_pools() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    for (player, clone) in [
        (10, create(9)),
        (20, create(2)),
        (10, automobile(11, 0xfedc_ba98, 5, 0)),
        (20, land_entity(3, 1, 2)),
    ] {
        assert!(
            sync.handle(player, ClientPacket::Clones(vec![clone]), |_| true)
                .is_some()
        );
        let events = world.events();
        let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
            panic!("expected one creation event");
        };
        assert!(world.resolve_creation(*handle, true));
    }

    let mut vehicle_tree = SyncTree::empty(&AUTOMOBILE_TREE);
    set_position(&mut vehicle_tree, 16, 17, 510, false);
    vehicle_tree.nodes[14] = Some(vehicle_health());
    let mut appearance = BitOutput::default();
    for colour in [17, 18, 19, 20, 21, 22] {
        appearance.write(8, colour);
    }
    appearance.write(1, 1);
    for component in [23, 24, 25] {
        appearance.write(8, component);
    }
    appearance.write(1, 0);
    appearance.write(8, 0);
    appearance.write(1, 1);
    appearance.write(5, 14);
    appearance.write(16, 0);
    appearance.write(1, 1);
    appearance.write(5, 4);
    appearance.write(1, 1);
    appearance.write(5, 5);
    appearance.write(2, 1);
    appearance.write(13, 0);
    appearance.write(1, 1);
    appearance.write(6, 14);
    appearance.write(8, 45);
    appearance.write(4, 6);
    appearance.write(1, 1);
    appearance.write(8, 33);
    appearance.write(2, 0);
    appearance.write(1, 1);
    appearance.write(8, 255);
    appearance.write(1, 0);
    appearance.write(1, 1);
    for character in b"RUST\0PAD" {
        appearance.write(7, usize::from(*character));
    }
    appearance.write(32, 3);
    appearance.write(32, 0xfedc_ba98);
    appearance.write(1, 1);
    appearance.write(1, 1);
    appearance.write(32, 0xffff_1234);
    appearance.write(32, 0x1234_ffff);
    appearance.write(1, 1);
    for width in [32, 32, 32, 32, 20] {
        appearance.write(width, 0);
    }
    appearance.write(3, 0);
    appearance.write(1, 1);
    for component in [151, 5, 37] {
        appearance.write(8, component);
    }
    appearance.write(5, 0);
    vehicle_tree.nodes[11] = Some(NodeData {
        bits: appearance.bytes,
        len: appearance.offset,
    });
    vehicle_tree.nodes[4] = Some(NodeData {
        bits: vec![0x80],
        len: 5,
    });
    vehicle_tree.nodes[6] = Some(NodeData {
        bits: vec![0x40],
        len: 3,
    });
    let mut game_state = BitOutput::default();
    game_state.write(7, 26);
    game_state.write(5, 0b01001);
    game_state.write(3, 0);
    game_state.write(1, 1);
    game_state.write(1, 1);
    game_state.write(4, 1);
    game_state.write(5, 2);
    game_state.write(14, 0);
    game_state.write(7, 0b010_0001);
    game_state.write(4, 7);
    game_state.write(4, 3);
    game_state.write(8, 0);
    game_state.write(8, 0);
    game_state.write(3, 0);
    game_state.write(2, 0b10);
    game_state.write(22, 0);
    game_state.write(23, 0);
    game_state.write(1, 1);
    game_state.write(8, 0);
    game_state.write(1, 1);
    game_state.write(32, u32::MAX as usize);
    vehicle_tree.nodes[5] = Some(NodeData {
        bits: game_state.bytes,
        len: game_state.offset,
    });
    let mut steering = BitOutput::default();
    steering.write(10, (1 << 9) | 127);
    vehicle_tree.nodes[21] = Some(NodeData {
        bits: steering.bytes,
        len: steering.offset,
    });
    let mut info = BitOutput::default();
    info.write(1, 1);
    info.write(32, rage_hash("entity_pools".bytes()) as usize);
    vehicle_tree.nodes[9] = Some(NodeData {
        bits: info.bytes,
        len: info.offset,
    });
    let mut script_state = BitOutput::default();
    script_state.write(35, 0);
    script_state.write(1, 1);
    script_state.write(16, 0);
    script_state.write(4, 7);
    vehicle_tree.nodes[8] = Some(NodeData {
        bits: script_state.bytes,
        len: script_state.offset,
    });
    let mut orientation = BitOutput::default();
    orientation.write(2, 3);
    for component in [1126, 730, 567] {
        orientation.write(11, component);
    }
    vehicle_tree.nodes[18] = Some(NodeData {
        bits: orientation.bytes,
        len: orientation.offset,
    });
    let mut velocity = BitOutput::default();
    for component in [48, 0x800 | 64, 192] {
        velocity.write(12, component);
    }
    vehicle_tree.nodes[19] = Some(NodeData {
        bits: velocity.bytes,
        len: velocity.offset,
    });
    let mut angular = BitOutput::default();
    angular.write(1, 0);
    for component in [16, 0x200 | 32, 64] {
        angular.write(10, component);
    }
    vehicle_tree.nodes[20] = Some(NodeData {
        bits: angular.bytes,
        len: angular.offset,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 1);
    emit_client_update(vehicle_tree.schema, &mut payload, &vehicle_tree.nodes, true);
    let update = || {
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 11,
            uniqifier: 14,
            payload: payload.bytes.clone(),
        }])
    };
    let vehicle = world.entity_for_object(11).unwrap();
    assert_eq!(vehicle.population, 5);
    let original = world.entity_coordinates(vehicle.handle).unwrap();
    sync.handle(20, update(), |_| true).unwrap();
    assert_eq!(world.entity_coordinates(vehicle.handle), Some(original));
    assert_eq!(
        world.entity_for_handle(vehicle.handle).unwrap().population,
        5
    );
    sync.handle(10, update(), |_| true).unwrap();
    assert_eq!(
        world.entity_coordinates(vehicle.handle),
        Some([-108.0, 0.0, 94.0])
    );

    let mut tree = SyncTree::empty(&PLAYER_TREE);
    set_position(&mut tree, 28, 29, 513, true);
    let mut state = BitOutput::default();
    state.write(29, 0);
    state.write(1, 1);
    state.write(13, 11);
    state.write(1, 1);
    state.write(5, 1);
    tree.nodes[4] = Some(NodeData {
        bits: state.bytes,
        len: state.offset,
    });
    tree.nodes[9] = Some(ped_health(Some(500), 420, 123));
    tree.nodes[12] = Some(NodeData {
        bits: 0x1234_5678_u32.to_be_bytes().to_vec(),
        len: 32,
    });
    tree.nodes[17] = Some(NodeData {
        bits: vec![32, 0x80 | 64],
        len: 16,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
    sync.handle(
        20,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 2,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();
    let rider = world.entity_for_object(2).unwrap();
    assert_eq!(
        world.entity_coordinates(rider.handle),
        Some([-108.0, 0.0, 94.0])
    );
    assert!(
        world
            .entities_in_radius([-108., 0., 94.], 0.5, 1, true, &BTreeSet::new())
            .contains(&rider.handle)
    );
    let mut deceased = SyncTree::empty(&PLAYER_TREE);
    deceased.nodes[9] = Some(ped_health(Some(200), 0, 0));
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(deceased.schema, &mut payload, &deceased.nodes, false);
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 9,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();

    let directory = tempfile::tempdir()?;
    let resources = directory.path().join("resources");
    let resource = resources.join("entity_pools");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        include_str!("../../../../../tests/fixtures/onesync-entity-pools/probe.lua"),
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_owned();
    config.start_resources.push("entity_pools".to_owned());
    let state = StartupState::new(&config);
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&resources)?,
        &config,
        state.clone(),
        None,
        None,
        Some(world.clone()),
    )?;
    assert_eq!(
        StartupState::read(&state).text_convar("entity_pool_verified"),
        "1"
    );
    tree.nodes[9] = Some(ped_health(None, 400, 100));
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
    sync.handle(
        20,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 2,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();
    let health = world.entity_for_handle(rider.handle).unwrap().health;
    assert_eq!(
        (health.current, health.maximum, health.armour),
        (400, 500, 100)
    );
    let mut exit_vehicle = BitOutput::default();
    exit_vehicle.write(30, 0);
    tree.nodes[4] = Some(NodeData {
        bits: exit_vehicle.bytes,
        len: exit_vehicle.offset,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
    sync.handle(
        20,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 2,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();
    let rider = world.entity_for_object(2).unwrap();
    assert_eq!(world.ped_vehicle(rider, false), None);
    assert_eq!(world.ped_vehicle(rider, true), Some(vehicle.handle));
    assert_eq!(world.seat_ped(vehicle, 1, false), None);
    assert_eq!(world.seat_ped(vehicle, 1, true), Some(rider.handle));
    vehicle_tree.nodes[20] = Some(NodeData {
        bits: vec![0x80],
        len: 2,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(
        vehicle_tree.schema,
        &mut payload,
        &vehicle_tree.nodes,
        false,
    );
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 11,
            uniqifier: 14,
            payload: payload.bytes,
        }]),
        |_| true,
    )
    .unwrap();
    assert_eq!(
        world
            .entity_for_handle(vehicle.handle)
            .unwrap()
            .angular_velocity,
        [0.0; 3]
    );
    sync.remove_peer(10);
    assert_eq!(world.entity_pool(1).len(), 1);
    assert_eq!(world.entity_pool(2).len(), 1);
    assert_eq!(world.entity_coordinates(vehicle.handle), None);
    assert_eq!(
        world.entity_coordinates(rider.handle),
        Some([54.0, 0.0, 94.0])
    );
    Ok(())
}

#[test]
fn natives_outside_the_public_list_match_stock() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        probe.join("probe.lua"),
        include_str!("../../../../../tests/fixtures/unlisted-natives/probe.lua"),
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("probe".to_owned());
    let mut onesync = OneSync::for_test(1);
    let world = onesync.create_script_world();
    let state = onesync.state.clone();
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        state.clone(),
        None,
        None,
        Some(world),
    )?;
    let stock = include_str!("../../../../../tests/fixtures/unlisted-natives/stock.log");
    let rows = StartupState::read(&state).text_convar("unlisted_rows");
    let comparable = |row: &&str| cfg!(windows) || !row.starts_with("UNLISTED|car|");
    assert_eq!(
        rows.lines().filter(comparable).collect::<Vec<_>>(),
        stock.lines().filter(comparable).collect::<Vec<_>>()
    );
    Ok(())
}
