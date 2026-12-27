use super::*;

#[test]
fn deletion_during_frame_delivery_is_applied_before_the_next_tick() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    let handle = world
        .spawn(
            0xeb70965f,
            SpawnKind::Automobile,
            [0., -3.25, 30., 60.],
            0x1234,
        )
        .unwrap();
    let id = world.entity_for_handle(handle).unwrap().object_id;
    sync.process_world(50);
    let serial = sync.entities[&id].uniqifier;
    sync.frame(10, 50).unwrap();
    assert!(sync.players[&10].visible.contains_key(&id));
    let ready = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            ready.wait();
            world.request_entity_deletion(handle);
        });
        ready.wait();
        sync.frame(10, 100);
    });
    sync.process_world(150);
    assert!(!sync.entities.contains_key(&id));
    assert!(world.entity_for_handle(handle).is_none());
    assert!(
        sync.players[&10]
            .pending_removals
            .contains_key(&(id, serial))
    );
    sync.frame(10, 150).unwrap();
    assert!(!sync.players[&10].visible.contains_key(&id));
}

#[test]
fn server_owned_clone_joins_a_bucket_migrates_and_retires_its_id() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    let pool = world.object_ids();
    pool.lock().unwrap().grant(40, 4, |_| false);
    let handle = world
        .spawn(
            0xeb70965f,
            SpawnKind::Automobile,
            [0.0, -3.25, 30.0, 60.0],
            0x1234,
        )
        .unwrap();
    let created = world.entity_for_handle(handle).unwrap();
    let id = created.object_id;
    assert_eq!(id, 8191);
    assert!(pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
    assert_eq!(created.owner, 0);
    let [crate::server::WorldEvent::ServerCreated(event_handle)] = world.events()[..] else {
        panic!("missing server creation event");
    };
    assert_eq!(event_handle, handle);
    assert_eq!(world.set_entity_bucket(handle, 4), Some(0));
    assert!(world.set_state_bag(b"entity:8191", b"key", b"\x01", true));

    sync.process_world(50);
    assert_eq!(sync.entities[&id].owner, 0);
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);
    world.set_player_bucket(20, 4);
    sync.process_world(60);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 20);
    assert!(
        sync.state_bag_updates(20, &mut SentBags::default())
            .is_empty()
    );

    let frame = sync.frame(20, 60).unwrap();
    let bytes = frame_records(&frame[0]);
    let mut bits = BitReader::new(&bytes);
    assert_eq!(bits.read(3), Some(5));
    assert_eq!(bits.read(32), Some(60));
    assert_eq!(bits.read(32), Some(0));
    assert_eq!(bits.read(3), Some(1));
    assert_eq!(bits.read(13), Some(u64::from(id)));
    assert_eq!(bits.read(16), Some(20));
    assert_eq!(bits.read(4), Some(0));
    assert_eq!(bits.read(32), Some(50));
    assert_eq!(bits.read(16), Some(u64::from(sync.entities[&id].uniqifier)));
    assert_eq!(bits.read(32), Some(0));
    assert_eq!(bits.read(32), Some(0));
    assert_eq!(bits.read(32), Some(60));
    assert!(bits.read(12).unwrap() > 0);
    assert_eq!(bits.read(32), Some(0xeb70965f));
    assert_eq!(bits.read(4), Some(7));
    assert_eq!(
        sync.state_bag_updates(20, &mut SentBags::default()).len(),
        1
    );
    sync.frame(10, 60).unwrap();
    assert!(!sync.players[&10].visible.contains_key(&id));
    assert!(
        sync.state_bag_updates(10, &mut SentBags::default())
            .is_empty()
    );

    let uniqifier = sync.entities[&id].uniqifier;
    let update = || ClientClone::Sync {
        object_id: id,
        uniqifier,
        payload: vec![],
    };
    sync.handle(10, ClientPacket::Clones(vec![update()]), |_| false);
    assert!(sync.entities[&id].awaiting_owner);
    sync.handle(20, ClientPacket::Clones(vec![update()]), |_| false);
    assert!(!sync.entities[&id].awaiting_owner);

    sync.remove_peer(20);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 0);
    world.set_player_bucket(10, 4);
    sync.process_world(70);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 10);
    sync.frame(10, 70).unwrap();
    assert!(sync.players[&10].visible.contains_key(&id));

    sync.settings.protect_server_entities = true;
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Remove {
            object_id: id,
            uniqifier,
        }]),
        |_| false,
    );
    assert!(world.entity_for_handle(handle).is_some());
    world.request_entity_deletion(handle);
    sync.process_world(80);
    assert!(world.entity_for_handle(handle).is_none());
    assert!(!sync.entities.contains_key(&id));
    assert!(
        sync.players[&10]
            .pending_removals
            .contains_key(&(id, uniqifier))
    );
    assert!(world.state_bag_value(b"entity:8191", b"key").is_none());
    assert!(pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
    sync.frame(10, 81).unwrap();
    sync.handle(
        10,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: id,
            uniqifier,
        }]),
        |_| false,
    );
    sync.process_world(90);
    assert!(!pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
    let next = world.spawn(1, SpawnKind::Bike, [0.0; 4], 0).unwrap();
    assert_eq!(world.entity_for_handle(next).unwrap().object_id, id);
}

#[test]
fn server_created_ped_uses_ped_clone_nodes_at_both_object_id_widths() {
    let model = 0x7b68_8600;
    let resource = 0x1234_5678;
    let position = [12.5, -14.75, 35.25];
    let heading = -45.0;
    for extended_ids in [false, true] {
        let world = ScriptWorld::default();
        let mut sync = Replication::new(if extended_ids {
            codec::WireFormat::Extended
        } else {
            codec::WireFormat::Standard
        });
        sync.set_script_world(world.clone());
        let handle = world
            .spawn(
                model,
                SpawnKind::Ped,
                [position[0], position[1], position[2], heading],
                resource,
            )
            .unwrap();
        let entity = world.entity_for_handle(handle).unwrap();
        assert_eq!(entity.kind, 1);
        assert_eq!(entity.owner, 0);
        assert_eq!(entity.rotation[2], heading);
        assert_eq!(entity.desired_heading, heading);
        sync.process_world(100);
        let clone = sync.entities.get_mut(&entity.object_id).unwrap();
        assert_eq!(clone.entity_type, 6);
        let payload = clone.tree.encode(CREATE, false).unwrap();
        let mut bits = Bits::new(&payload);
        assert_eq!(bits.read(2), Some(0));
        assert_eq!(bits.read(4), Some(7));
        assert_eq!(bits.read(32), Some(model as usize));
        bits.skip(16).unwrap();
        assert_eq!(bits.read(1), Some(0));
        assert_eq!(bits.read(32), Some(0x87bf_f09a));
        assert_eq!(bits.read(3), Some(0b010));
        assert_eq!(bits.read(if extended_ids { 16 } else { 13 }), Some(200));
        assert_eq!(bits.read(1), Some(0));
        assert_eq!(bits.read(1), Some(1));
        assert!(clone.tree.encode(UPDATE, true).is_some());
        assert!(clone.tree.encode(UPDATE, false).is_some());
        let data = clone.tree.entity_data(6);
        assert_eq!((data.model, data.population), (model, 7));
        assert_eq!(data.flags.script_hash, Some(resource));
        assert!(data.coordinates.has_position);
        for (actual, expected) in data.coordinates.position.into_iter().zip(position) {
            assert!((actual - expected).abs() < 0.02);
        }
        assert!((data.desired_heading - heading).abs() < 3.0);
    }
}

#[test]
fn server_spawn_uses_each_vehicle_tree_initial_layout() {
    let model = 0x7b68_8600;
    for (kind, expected_type, doors) in [
        (SpawnKind::Automobile, 0, true),
        (SpawnKind::Bike, 1, false),
        (SpawnKind::Boat, 2, false),
        (SpawnKind::Helicopter, 4, true),
        (SpawnKind::Plane, 9, false),
        (SpawnKind::Submarine, 10, false),
        (SpawnKind::Trailer, 12, true),
        (SpawnKind::Train, 13, false),
    ] {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        near_player(&mut sync, &world, 10, 1);
        let handle = world
            .spawn(model, kind, [22.25, -33.5, 52.125, 265.0], 1)
            .unwrap();
        let entity = world.entity_for_handle(handle).unwrap();
        assert_eq!(entity.model, model);
        assert_eq!(entity.population, 7);
        assert_eq!(entity.net_type, expected_type);
        assert!((entity.rotation[2] + 95.0).abs() < 0.1);
        assert_eq!(entity.flags.script_hash, Some(1));
        assert_eq!(
            world.entity_coordinates(handle),
            Some([22.25, -33.5, 52.125])
        );
        assert!(world.entity_pool(2).contains(&handle));
        let id = entity.object_id;
        sync.process_world(80);
        let clone = sync.entities.get_mut(&id).unwrap();
        assert_eq!(clone.owner, 10);
        assert_eq!(clone.entity_type, expected_type);
        assert_eq!(
            entity.rotation,
            clone.tree.entity_data(expected_type).rotation
        );
        let [x, y] = clone.position().unwrap();
        assert!((x - 22.25).abs() < 0.02);
        assert!((y + 33.5).abs() < 0.02);

        let create = clone.tree.encode(CREATE, false).unwrap();
        let mut bits = Bits::new(&create);
        assert_eq!(bits.read(32), Some(model as usize));
        assert_eq!(bits.read(4), Some(7));
        bits.read(74).unwrap();
        if doors {
            assert_eq!(bits.read(1), Some(1));
        }
        assert!(clone.tree.encode(UPDATE, true).is_some());
        sync.frame(10, 81).unwrap();
        assert!(sync.players[&10].visible.contains_key(&id));
    }
}

#[test]
fn server_objects_and_client_doors_follow_position_and_bucket_scope() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);

    let model = 0xb7d06f24;
    let object_handle = world
        .spawn(
            model,
            SpawnKind::Object { dynamic: true },
            [22.256, -31.512, 51.123, 0.0],
            1,
        )
        .unwrap();
    let object_id = world.entity_for_handle(object_handle).unwrap().object_id;
    sync.process_world(100);
    let object = &sync.entities[&object_id];
    assert_eq!(object.entity_type, 5);
    let [x, y] = object.position().unwrap();
    assert!((x - 22.256).abs() < 0.0001);
    assert!((y + 31.512).abs() < 0.0001);
    let payload = object.tree.encode(CREATE, false).unwrap();
    let mut bits = Bits::new(&payload);
    assert_eq!(bits.read(5), Some(4));
    assert_eq!(bits.read(32), Some(model as usize));
    assert_eq!(bits.read(1), Some(1));
    assert_eq!(bits.read(6), Some(0));

    let mut door = BitOutput::default();
    door.write(13, 91);
    door.write(32, 0xe9a60bd0);
    door.write(1, 1);
    door.write(18, 200);
    door.write(19, 100);
    door.write(19, 197000);
    door.write(1, 1);
    door.write(1, 0);
    door.write(1, 0);
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Create {
            object_id: 3,
            uniqifier: 4,
            entity_type: 3,
            creation_token: 1,
            payload: door.bytes,
        }]),
        |_| true,
    )
    .unwrap();
    let door_entity = world.entity_for_object(3).unwrap();
    assert_eq!(door_entity.kind, 3);
    assert!(world.resolve_creation(door_entity.handle, true));
    assert_eq!(
        sync.entities[&3].position().map(|pos| pos.map(f32::round)),
        Some([-21.0, 11.0])
    );

    world.set_player_bucket(20, 2);
    sync.process_world(101);
    sync.frame(20, 101).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&3));
    assert!(!sync.players[&20].visible.contains_key(&object_id));
    world.set_player_bucket(20, 0);
    sync.process_world(102);
    sync.frame(20, 102).unwrap();
    assert!(sync.players[&20].visible.contains_key(&3));
    assert!(sync.players[&20].visible.contains_key(&object_id));

    world.request_entity_deletion(door_entity.handle);
    world.request_entity_deletion(object_handle);
    sync.process_world(103);
    assert!(!sync.entities.contains_key(&3));
    assert!(!sync.entities.contains_key(&object_id));
}
