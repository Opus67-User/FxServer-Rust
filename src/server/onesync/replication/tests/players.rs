use super::*;

#[test]
fn reused_vehicle_id_does_not_restore_a_deleted_seat_on_partial_player_sync() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 20, 2);
    set_position(
        &mut sync.entities.get_mut(&2).unwrap().tree,
        28,
        29,
        513,
        true,
    );
    sync.add_peer(10);
    let spawn = |sync: &mut Replication, uniqifier| {
        let mut car = automobile(11, 0x1234, 5, 0);
        if let ClientClone::Create { uniqifier: id, .. } = &mut car {
            *id = uniqifier;
        }
        sync.handle(10, ClientPacket::Clones(vec![car]), |_| true)
            .unwrap();
        let vehicle = world.entity_for_object(11).unwrap();
        assert!(world.resolve_creation(vehicle.handle, true));
    };
    spawn(&mut sync, 14);
    let mut seat = BitOutput::default();
    seat.write(30, 1);
    seat.write(13, 11);
    seat.write(1, 1);
    seat.write(5, 1);
    seat.write(12, 0xabc);
    let mut tree = SyncTree::empty(&PLAYER_TREE);
    tree.nodes[4] = Some(NodeData {
        bits: seat.bytes,
        len: seat.offset,
    });
    let mut payload = BitOutput::default();
    payload.write(1, 0);
    emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
    let update = |sync: &mut Replication, payload| {
        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 2,
                uniqifier: 14,
                payload,
            }]),
            |_| true,
        )
        .unwrap();
    };
    update(&mut sync, payload.bytes.clone());
    assert_eq!(sync.player_vehicle(20), Some(11));
    let old = world.entity_for_object(11).unwrap();
    assert_eq!(world.seat_ped(old, 1, false), world.player_ped(20));
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Remove {
            object_id: 11,
            uniqifier: 14,
        }]),
        |_| true,
    )
    .unwrap();
    let focus = world.player_focus_position(20).unwrap();
    assert_eq!(focus[0], 54.0);
    spawn(&mut sync, 15);
    assert_eq!(world.player_focus_position(20), Some(focus));
    assert_eq!(sync.player_vehicle(20), None);
    let ped = &sync.entities[&2];
    assert_eq!(ped.node_revisions.as_ref().unwrap()[4], ped.revision);
    let mut state = ped.tree.nodes[4].as_ref().unwrap().reader();
    assert_eq!(state.read(30), Some(0));
    assert_eq!(state.read(12), Some(0xabc));
    update(&mut sync, client_update(3));
    let replacement = world.entity_for_object(11).unwrap();
    assert_eq!(world.seat_ped(replacement, 1, false), None);
    assert_eq!(
        world.ped_vehicle(world.entity_for_object(2).unwrap(), false),
        None
    );
    update(&mut sync, payload.bytes);
    assert_eq!(sync.player_vehicle(20), Some(11));
    assert_eq!(world.seat_ped(replacement, 1, false), world.player_ped(20));
}

#[test]
fn only_the_owner_can_create_update_and_remove_a_player() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| false);
    assert!(sync.entities.is_empty());
    sync.handle(
        10,
        ClientPacket::Clones(vec![create(24), create(25)]),
        |_| true,
    );
    assert_eq!(sync.players[&10].entity_id, Some(24));
    assert!(!sync.entities.contains_key(&25));

    sync.handle(
        20,
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 24,
            uniqifier: 14,
            payload: client_update(0b11011),
        }]),
        |_| true,
    );
    assert_eq!(sync.entities[&24].revision, 1);

    sync.handle(
        10,
        ClientPacket::Clones(vec![
            ClientClone::Timestamp(50),
            ClientClone::Frame(1),
            ClientClone::Sync {
                object_id: 24,
                uniqifier: 14,
                payload: client_update(0b11011),
            },
        ]),
        |_| true,
    );
    assert_eq!(sync.entities[&24].revision, 2);
    assert_eq!(sync.entities[&24].timestamp, 50);

    sync.handle(
        10,
        ClientPacket::Clones(vec![
            ClientClone::Timestamp(51),
            ClientClone::Frame(2),
            ClientClone::Sync {
                object_id: 24,
                uniqifier: 14,
                payload: client_update(0b11011),
            },
        ]),
        |_| true,
    );
    assert_eq!(sync.entities[&24].revision, 3);
    assert_eq!(sync.entities[&24].timestamp, 51);

    let waiting = frame_records(&sync.frame(20, 51).unwrap()[0]);
    let mut reader = BitReader::new(&waiting);
    assert_eq!(reader.read(3), Some(5));
    assert_eq!(reader.read(64), Some(51_u64 << 32));
    assert_eq!(reader.read(3), Some(7));
    assert!(sync.players[&20].visible.is_empty());
    sync.handle(20, ClientPacket::Clones(vec![create(25)]), |_| true);

    let other = frame_records(&sync.frame(20, 52).unwrap()[0]);
    let mut reader = BitReader::new(&other);
    assert_eq!(reader.read(3), Some(5));
    assert_eq!(reader.read(64), Some(52_u64 << 32));
    assert_eq!(reader.read(3), Some(1));
    assert_eq!(reader.read(13), Some(24));
    assert_eq!(reader.read(16), Some(10));

    assert!(sync.remove_peer(10).is_empty());
    assert!(!sync.entities.contains_key(&24));
    let remove = frame_records(&sync.frame(20, 53).unwrap()[0]);
    let mut reader = BitReader::new(&remove);
    assert_eq!(reader.read(3), Some(5));
    assert_eq!(reader.read(64), Some(53_u64 << 32));
    assert_eq!(reader.read(3), Some(3));
    assert!(sync.players[&20].pending_removals.contains_key(&(24, 14)));
    sync.handle(
        20,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: 24,
            uniqifier: 14,
        }]),
        |_| false,
    );
    assert!(sync.players[&20].pending_removals.is_empty());
}

#[test]
fn migrates_visible_vehicle_and_ped_clones_on_disconnect() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![
            create(24),
            land_entity(25, 0, 2),
            land_entity(26, 6, 1),
        ]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    assert_eq!(sync.players[&10].entity_id, Some(24));
    assert_eq!(sync.entities[&25].entity_type, 0);
    assert_eq!(sync.entities[&26].entity_type, 6);
    sync.frame(20, 42).unwrap();
    for id in [24, 25, 26] {
        assert_eq!(sync.players[&20].visible[&id].create_frame, Some(1));
    }
    assert_eq!(sync.remove_peer(10), [(25, 20), (26, 20)]);
    assert_eq!(
        sync.entities.keys().copied().collect::<Vec<_>>(),
        [25, 26, 27]
    );
    assert_eq!(sync.entities[&25].owner, 20);
    assert_eq!(sync.entities[&26].owner, 20);
    assert_eq!(sync.players[&20].pending_removals.len(), 1);
}

#[test]
fn ranks_at_most_five_relevant_slots_using_the_first_three_dimensional_focus() {
    let mut sync = Replication::default();
    for (id, slot) in [(12, 21), (11, 25), (10, 23), (9, 24), (8, 22), (1, 16)] {
        sync.add_peer_at(id, slot);
    }
    let candidates = || {
        [
            (12, 10.0, 0.0),
            (11, 7.0, 12.0),
            (10, 15.0, 0.0),
            (9, 8.0, 4.0),
            (8, 11.0, 0.0),
            (1, 7.0, 0.0),
        ]
        .into_iter()
        .map(|(id, x, z)| Recipient {
            id,
            bucket: 0,
            focus: Some([x, 0.0, z]),
            camera_position: Some([7.0, 0.0, 0.0]),
            camera_rotation: None,
            fog_origin: None,
            vehicle: None,
        })
    };
    assert_eq!(
        sync.closest_candidate(Some([7.0, 0.0, 0.0]), candidates()),
        Some(12)
    );
    assert_eq!(
        sync.closest_candidate(Some([0.0; 3]), candidates()),
        Some(11)
    );
    assert_eq!(sync.closest_candidate(None, candidates()), Some(11));
    assert_eq!(
        sync.closest_candidate(
            Some([7.0, 0.0, 0.0]),
            candidates().filter(|peer| peer.id != 10)
        ),
        Some(1)
    );
}

#[test]
fn ped_control_requires_the_current_owner_and_a_visible_target_in_the_same_bucket() {
    let (mut sync, world) = big_world(3);
    sync.handle(1, ClientPacket::Clones(vec![land_entity(25, 6, 1)]), |_| {
        true
    })
    .unwrap();
    let handle = world.entity_for_object(25).unwrap().handle;
    assert!(world.resolve_creation(handle, true));
    let take = |sync: &mut Replication, sender, target| {
        sync.handle(
            sender,
            ClientPacket::Clones(vec![ClientClone::Takeover {
                object_id: 25,
                client_id: target,
            }]),
            |id| id == 25,
        )
        .unwrap()
        .transfers
    };
    assert!(take(&mut sync, 1, 2).is_empty());
    sync.frame(2, 10).unwrap();
    sync.frame(3, 10).unwrap();
    assert!(take(&mut sync, 3, 2).is_empty());
    world.set_player_bucket(2, 8);
    assert!(take(&mut sync, 1, 2).is_empty());
    world.set_player_bucket(2, 0);
    world.set_entity_bucket(handle, 8);
    assert!(take(&mut sync, 1, 2).is_empty());
    world.set_entity_bucket(handle, 0);
    assert_eq!(take(&mut sync, 1, 2), [(25, 2)]);
    assert_eq!(sync.players[&3].visible[&25].sent_frame, 0);
    assert!(take(&mut sync, 1, 3).is_empty());
    assert_eq!(take(&mut sync, 2, 1), [(25, 1)]);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 1);
    assert_eq!(
        world.entity_for_handle(handle).unwrap().first_owner,
        Some(1)
    );
}

#[test]
fn bucket_exit_culls_the_owners_copy_and_recreates_it_on_return() {
    for arq in [false, true] {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.update_settings(ReplicationSettings {
            arq,
            ..Default::default()
        });
        sync.add_peer(1);
        sync.handle(
            1,
            ClientPacket::Clones(vec![create(1), land_entity(2, 0, 2)]),
            |_| true,
        );
        for event in world.events() {
            if let crate::server::WorldEvent::Creating(handle) = event {
                assert!(world.resolve_creation(handle, true));
            }
        }
        let revision = sync.entities[&2].revision;
        let records = |sync: &mut Replication, now| {
            sync.frame(1, now)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .collect::<Vec<_>>()
        };
        assert_eq!(world.set_player_bucket(1, 9), Some(0));
        assert!(records(&mut sync, 100).contains(&WireRecord::Cull(2, 14)));
        sync.handle(
            1,
            ClientPacket::Clones(vec![
                vehicle_position_update(Some(513)),
                ClientClone::Remove {
                    object_id: 2,
                    uniqifier: 14,
                },
            ]),
            |_| true,
        );
        assert_eq!(sync.entities[&2].revision, revision);
        assert_eq!(world.entity_for_object(2).unwrap().bucket, 0);
        sync.handle(
            1,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 2,
                uniqifier: 14,
            }]),
            |_| true,
        );
        assert!(records(&mut sync, 200).is_empty());
        assert_eq!(world.set_player_bucket(1, 0), Some(9));
        assert!(records(&mut sync, 300).contains(&WireRecord::Create(2, 14)));
        if arq {
            assert!(records(&mut sync, 360).contains(&WireRecord::Create(2, 14)));
            sync.handle(
                1,
                ClientPacket::Acks(vec![Ack::Create {
                    object_id: 2,
                    uniqifier: 14,
                }]),
                |_| true,
            );
        }
        sync.handle(
            1,
            ClientPacket::Clones(vec![ClientClone::Remove {
                object_id: 2,
                uniqifier: 14,
            }]),
            |_| true,
        );
        assert!(world.entity_for_object(2).is_none());
    }
}

#[test]
fn transfers_only_visible_vehicles_from_their_current_owner() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    for event in world.events() {
        let crate::server::WorldEvent::Creating(handle) = event else {
            panic!("unexpected initial world event");
        };
        assert!(world.resolve_creation(handle, true));
    }
    assert_eq!(world.entity_for_object(25).unwrap().first_owner, Some(10));
    assert!(!sync.can_request_control(20, 10, 25));
    sync.frame(20, 42).unwrap();
    assert!(sync.can_request_control(20, 10, 25));
    assert!(!sync.can_request_control(20, 10, 24));

    assert!(sync.transfer_entity(20, 10, 25).is_empty());
    let transfer = ClientClone::Takeover {
        object_id: 25,
        client_id: 20,
    };
    let batch = sync
        .handle(10, ClientPacket::Clones(vec![transfer]), |_| true)
        .unwrap();
    assert_eq!(batch.transfers, [(25, 20)]);
    assert_eq!(sync.entities[&25].owner, 20);
    let transferred = world.entity_for_object(25).unwrap();
    assert_eq!(transferred.owner, 20);
    assert_eq!(transferred.first_owner, Some(10));
    assert!(sync.entities[&25].awaiting_owner);
    assert!(sync.remove_peer(10).is_empty());
    assert!(sync.entities.contains_key(&25));
    sync.add_peer(10);
    let retained = world.entity_for_handle(transferred.handle).unwrap();
    assert_eq!(retained.owner, 20);
    assert_eq!(retained.first_owner, None);
    let frame = frame_records(&sync.frame(20, 43).unwrap()[0]);
    let mut reader = BitReader::new(&frame);
    assert_eq!(reader.read(3), Some(5));
    reader.read(64).unwrap();
    assert_eq!(reader.read(3), Some(3));
    assert_eq!(reader.read(1), Some(0));
    assert_eq!(reader.read(13), Some(24));
    reader.read(16).unwrap();
    assert_eq!(reader.read(3), Some(2));
    assert_eq!(reader.read(13), Some(25));
    assert_eq!(reader.read(16), Some(20));
}

#[test]
fn prioritizes_players_and_vehicles_without_starving_population() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    let mut clones = (1..=20).map(|id| land_entity(id, 6, 1)).collect::<Vec<_>>();
    clones.extend([create(50), land_entity(51, 0, 2)]);
    sync.handle(10, ClientPacket::Clones(clones), |_| true);
    sync.handle(20, ClientPacket::Clones(vec![create(52)]), |_| true);
    sync.frame(20, 42).unwrap();
    assert_eq!(sync.players[&20].visible[&50].create_frame, Some(1));
    assert_eq!(sync.players[&20].visible[&51].create_frame, Some(1));
    assert!(!sync.players[&20].visible.contains_key(&20));
    sync.frame(20, 62).unwrap();
    assert_eq!(sync.players[&20].visible[&20].create_frame, Some(2));
}

#[test]
fn preserves_occupied_vehicle_when_its_owner_disconnects() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![
            create(24),
            land_entity(25, 0, 2),
            land_entity(26, 0, 2),
        ]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    let mut state = BitOutput::default();
    state.write(30, 1);
    state.write(13, 25);
    state.write(1, 1);
    state.write(5, 1);
    sync.entities.get_mut(&27).unwrap().tree.nodes[4] = Some(NodeData {
        bits: state.bytes,
        len: state.offset,
    });

    assert_eq!(sync.player_vehicle(20), Some(25));
    set_position(
        &mut sync.entities.get_mut(&27).unwrap().tree,
        28,
        29,
        512,
        true,
    );
    set_position(
        &mut sync.entities.get_mut(&25).unwrap().tree,
        16,
        17,
        520,
        false,
    );
    assert_eq!(sync.player_position(20), Some([0.0, 0.0]));
    assert_eq!(
        sync.population_positions().collect::<Vec<_>>(),
        [(20, 0, [432.0, 0.0])]
    );
    sync.frame(20, 42).unwrap();
    assert_eq!(sync.remove_peer(10), [(25, 20), (26, 20)]);
    assert_eq!(sync.entities[&25].owner, 20);
    assert!(sync.entities[&25].awaiting_owner);
    assert_eq!(sync.entities[&26].owner, 20);
    assert!(!sync.id_is_pending(25));
    assert!(!sync.id_is_pending(26));
}
