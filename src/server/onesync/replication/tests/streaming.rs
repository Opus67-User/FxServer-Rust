use super::*;

#[test]
fn distance_culling_settings_control_distant_occupied_vehicle_visibility() {
    for (culling, vehicles, visible) in [
        (None, None, true),
        (Some(b"true".as_slice()), Some(b"true".as_slice()), false),
        (Some(b"false"), Some(b"true"), true),
    ] {
        let mut sync = wire_pair(None);
        let mut state = StartupState::write(&sync.state);
        if let Some(value) = culling {
            state.set_convar(b"onesync_distanceCulling", value);
        }
        if let Some(value) = vehicles {
            state.set_convar(b"onesync_distanceCullVehicles", value);
        }
        drop(state);
        sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
            .unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        for (id, sector_node, offset_node, sector, player) in [
            (1, 28, 29, 522, true),
            (2, 16, 17, 522, false),
            (65, 28, 29, 512, true),
        ] {
            set_position(
                &mut sync.replication.entities.get_mut(&id).unwrap().tree,
                sector_node,
                offset_node,
                sector,
                player,
            );
        }
        let mut seat = BitOutput::default();
        seat.write(30, 1);
        seat.write(13, 2);
        seat.write(1, 1);
        seat.write(5, 1);
        sync.replication.entities.get_mut(&1).unwrap().tree.nodes[4] = Some(NodeData {
            bits: seat.bytes,
            len: seat.offset,
        });

        sync.refresh_settings();
        sync.process_world(100);
        let records: Vec<_> = sync
            .frame(2, 100)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert!(records.contains(&WireRecord::Create(1, 14)));
        assert_eq!(records.contains(&WireRecord::Create(2, 14)), visible);
    }
}

#[test]
fn radius_frequency_changes_moving_object_update_intervals_by_distance() {
    for (enabled, distance, interval) in [
        (b"true".as_slice(), 108.0, 150),
        (b"true", 324.0, 250),
        (b"false", 108.0, 50),
        (b"false", 324.0, 50),
    ] {
        let world = ScriptWorld::default();
        let mut sync = wire_pair(Some(&world));
        StartupState::write(&sync.state).set_convar(b"onesync_radiusFrequency", enabled);
        near_player(&mut sync.replication, &world, 1, 1);
        near_player(&mut sync.replication, &world, 2, 65);
        let handle = world
            .spawn(
                0xb7d06f24,
                SpawnKind::Object { dynamic: true },
                [distance, 0.0, 94.0, 0.0],
                1,
            )
            .unwrap();
        let object_id = world.entity_for_handle(handle).unwrap().object_id;
        sync.refresh_settings();
        sync.process_world(100);
        let records = |sync: &mut OneSync, time| {
            sync.frame(2, time)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .collect::<Vec<_>>()
        };
        assert!(
            records(&mut sync, 100)
                .iter()
                .any(|record| { matches!(record, WireRecord::Create(id, _) if *id == object_id) })
        );
        let move_object = |sync: &mut OneSync, offset| {
            let object = sync.replication.entities.get_mut(&object_id).unwrap();
            let mut position = BitOutput::default();
            position.write(1, 0);
            position.write(12, offset);
            position.write(12, 0);
            position.write(12, 4095);
            object.tree.nodes[17] = Some(NodeData {
                bits: position.bytes,
                len: position.offset,
            });
            object.revision += 1;
        };
        move_object(&mut sync, 50);
        assert!(
            records(&mut sync, 120)
                .iter()
                .any(|record| { matches!(record, WireRecord::Update(id, ..) if *id == object_id) })
        );
        move_object(&mut sync, 100);
        for (now, expect_update) in [(120 + interval - 1, false), (120 + interval, true)] {
            let update = sync.frame(2, now).unwrap().iter().any(|packet| {
                outbound_records(packet)
                    .iter()
                    .any(|record| matches!(record, WireRecord::Update(id, ..) if *id == object_id))
            });
            assert_eq!(update, expect_update, "at {distance} units and {now} ms");
        }
    }
}

#[test]
fn vehicle_updates_depend_on_the_last_sent_frame_and_recover_missing_nodes() {
    let mut sync = parked_vehicle();
    let tree = &sync.replication.entities[&2].tree;
    let full = tree.encode(UPDATE, false).unwrap();
    let sparse = tree.encode_nodes(UPDATE, false, 1 << 17).unwrap();
    assert_ne!(sparse, full);
    assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, full.clone())));
    for n in 3..=14 {
        assert!(
            !received(&mut sync, n)
                .iter()
                .any(|r| matches!(r, WireRecord::Update(2, ..)))
        );
    }
    for (frame, dependency) in [(15, 2), (16, 15)] {
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        assert!(received(&mut sync, frame).contains(&WireRecord::Update(
            2,
            14,
            dependency,
            sparse.clone()
        )));
    }
    sync.nack(2, &missing_frames(16, 15, 15));
    assert!(received(&mut sync, 17).contains(&WireRecord::Update(2, 14, 0, full)));
    sync.nack(2, &missing_frames(17, 1, 1));
    assert!(received(&mut sync, 18).contains(&WireRecord::Create(2, 14)));
}

#[test]
fn arq_vehicle_deltas_include_all_nodes_since_the_last_confirmed_frame() {
    let mut sync = parked_vehicle();
    sync.replication.update_settings(ReplicationSettings {
        arq: true,
        ..Default::default()
    });
    let tree = &sync.replication.entities[&2].tree;
    let full = tree.encode(UPDATE, false).unwrap();
    let sparse = tree.encode_nodes(UPDATE, false, 1 << 17).unwrap();
    assert_ne!(sparse, full);
    assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, full.clone())));
    sync.replication.handle_ack(2, &frame_ack(2, &[], &[]));
    sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
        .unwrap();
    assert!(received(&mut sync, 3).contains(&WireRecord::Update(2, 14, 2, sparse.clone())));
    sync.route(1, &clone_wire(&[vehicle_position_update(Some(512))]))
        .unwrap();
    assert!(received(&mut sync, 4).contains(&WireRecord::Update(2, 14, 2, full.clone())));
    sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
        .unwrap();
    assert!(received(&mut sync, 5).contains(&WireRecord::Update(2, 14, 2, full)));
    assert!(sync.replication.handle_ack(2, &frame_ack(4, &[], &[])));
    sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
        .unwrap();
    assert!(received(&mut sync, 6).contains(&WireRecord::Update(2, 14, 4, sparse)));
}

#[test]
fn driver_and_vehicle_keep_independent_update_dependencies() {
    let mut sync = parked_vehicle();
    received(&mut sync, 2);
    let turn = ClientClone::Sync {
        object_id: 1,
        uniqifier: 14,
        payload: client_update(0b10101),
    };
    sync.route(1, &clone_wire(&[turn])).unwrap();
    let driver = received(&mut sync, 3);
    assert!(matches!(
        driver.as_slice(),
        [WireRecord::Update(1, 14, 2, _)]
    ));
    sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
        .unwrap();
    let car = received(&mut sync, 4);
    assert!(matches!(car.as_slice(), [WireRecord::Update(2, 14, 2, _)]));
    sync.nack(2, &missing_frames(4, 4, 4));
    let repair = received(&mut sync, 5);
    assert!(matches!(
        repair.as_slice(),
        [WireRecord::Update(2, 14, 0, _)]
    ));
}

#[test]
fn idle_vehicle_observes_sync_delay_without_advancing_the_dependency() {
    let mut sync = parked_vehicle();
    received(&mut sync, 2);
    received(&mut sync, 3);
    sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
        .unwrap();
    let updates = |sync: &mut OneSync, time| {
        sync.frame(2, time)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .filter_map(|record| match record {
                WireRecord::Update(2, _, dependency, _) => Some(dependency),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(updates(&mut sync, 181).is_empty());
    assert_eq!(updates(&mut sync, 240), [2]);
}
