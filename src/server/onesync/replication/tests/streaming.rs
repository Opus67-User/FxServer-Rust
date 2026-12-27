use super::*;
use std::time::Duration;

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

#[test]
fn indexed_big_frames_match_full_scan_across_moves_and_radius_changes() {
    let (mut indexed, world) = big_world(160);
    let (mut reference, control) = big_world(160);
    for step in 0..6 {
        for (sync, state) in [(&mut indexed, &world), (&mut reference, &control)] {
            if step == 0 {
                for (&id, entity) in &mut sync.entities {
                    set_position(
                        &mut entity.tree,
                        28,
                        29,
                        400 + usize::from(id / 8) * 24,
                        true,
                    );
                }
            }
            if step == 1 {
                set_position(
                    &mut sync.entities.get_mut(&2).unwrap().tree,
                    28,
                    29,
                    624,
                    true,
                );
                state.set_player_bucket(3, 5);
            }
            if step == 3 {
                state.set_player_culling_radius(1, 2000.0);
            }
            if step == 4 {
                state.set_player_culling_radius(1, 0.0);
                set_position(
                    &mut sync.entities.get_mut(&1).unwrap().tree,
                    28,
                    29,
                    624,
                    true,
                );
            }
        }
        let index = indexed.spatial_index().unwrap();
        if step == 2 {
            for state in [&world, &control] {
                state.set_entity_culling_radius(
                    state.entity_for_object(100).unwrap().handle,
                    30000.0,
                );
            }
        }
        for player in [1, 2, 22, 107, 159] {
            let time = (step + 1) * 100;
            let expected = reference.frame(player, time).unwrap();
            let actual = indexed
                .frame_for_tick(player, time, None, &BTreeSet::new(), Some(&index))
                .unwrap();
            assert_eq!(actual, expected, "step {step}, player {player}");
            assert_eq!(
                slot_changes(&mut indexed, player),
                slot_changes(&mut reference, player)
            );
        }
    }
}

#[test]
fn indexed_frames_follow_bucket_changes_during_a_tick() {
    let (mut indexed, world) = big_world(160);
    let (mut reference, control) = big_world(160);
    for state in [&world, &control] {
        for id in 81..=160 {
            assert_eq!(state.set_player_bucket(id, -1), Some(0));
        }
    }
    for step in 1..=6 {
        let index = indexed.spatial_index().unwrap();
        for state in [&world, &control] {
            let handle = state.entity_for_object(82).unwrap().handle;
            match step {
                2 => assert_eq!(state.set_player_bucket(81, 0), Some(-1)),
                3 => assert_eq!(state.set_entity_bucket(handle, 0), Some(-1)),
                4 => assert_eq!(state.set_player_bucket(82, -1), Some(-1)),
                5 => assert_eq!(state.set_player_bucket(1, -1), Some(0)),
                _ => {}
            }
        }
        for player in [1, 2, 81, 82, 160] {
            let actual =
                indexed.frame_for_tick(player, step * 60, None, &BTreeSet::new(), Some(&index));
            let expected = reference.frame(player, step * 60);
            assert_eq!(actual, expected, "step {step}, player {player}");
            assert_eq!(
                slot_changes(&mut indexed, player),
                slot_changes(&mut reference, player)
            );
        }
    }
}

#[test]
fn shared_frame_deltas_keep_per_recipient_node_masks() {
    let (sync, _) = big_world(128);
    let index = sync.spatial_index().unwrap();
    let entity = &sync.entities[&1];
    let sector = 1 << 28;
    let offset = 1 << 29;
    let encode = |mask| entity.tree.encode_nodes(UPDATE, false, mask);
    assert_ne!(encode(sector), encode(offset));
    for mask in [sector, offset, sector | offset, 0, sector] {
        assert_eq!(
            index.delta(1, entity, mask).as_deref(),
            encode(mask).as_deref()
        );
    }
}

#[test]
fn several_threads_build_the_same_frames_as_one() {
    let (mut single, world) = big_world(200);
    let (mut threaded, control) = big_world(200);
    let players: Vec<u16> = (1..=200).chain([999]).collect();
    for step in 1..=8 {
        for (sync, state) in [(&mut single, &world), (&mut threaded, &control)] {
            for (&id, entity) in &mut sync.entities {
                let sector = 400 + usize::from(id / 8 + step) * 9;
                set_position(&mut entity.tree, 28, 29, sector, true);
                entity.revision += 1;
            }
            state.set_player_bucket(3, i32::from(step % 3));
            state.set_player_visibility(5, step % 2 == 0, false);
        }
        let mut frames = [(&mut single, 1), (&mut threaded, 4)].map(|(sync, threads)| {
            sync.frame_work = Duration::from_secs(1);
            let index = sync.spatial_index();
            let time = u64::from(step) * 100;
            let occupied = BTreeSet::new();
            sync.frames_for_tick(
                &players,
                time,
                None,
                &occupied,
                index.as_ref(),
                threads,
                None,
            )
        });
        assert_eq!(frames[0].len(), players.len());
        assert!(frames[0][200].is_none());
        assert_eq!(std::mem::take(&mut frames[0]), frames[1], "step {step}");
        for player in 1..=200 {
            assert_eq!(
                slot_changes(&mut single, player),
                slot_changes(&mut threaded, player)
            );
        }
        let scope_events = |state: &ScriptWorld| {
            state
                .events()
                .into_iter()
                .filter_map(|event| match event {
                    crate::server::WorldEvent::Scope {
                        observer,
                        player,
                        entered,
                        ..
                    } => Some((observer, player, entered)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(scope_events(&world), scope_events(&control));
    }
}

#[test]
fn an_expired_deadline_leaves_only_the_end_of_the_order_for_later() {
    for threads in [1, 4] {
        let (mut sync, _) = big_world(160);
        sync.frame_work = Duration::from_secs(1);
        let players: Vec<u16> = (1..=160).collect();
        let index = sync.spatial_index();
        let occupied = BTreeSet::new();
        let deadline = Some(std::time::Instant::now());
        let frames = sync.frames_for_tick(
            &players,
            60,
            None,
            &occupied,
            index.as_ref(),
            threads,
            deadline,
        );
        assert!((8..160).contains(&frames.len()), "{}", frames.len());
        assert!(frames.iter().all(Option::is_some));
        for player in players {
            let sent = usize::from(player) <= frames.len();
            assert_eq!(sync.players[&player].server_frame, u64::from(sent));
        }
    }
}
