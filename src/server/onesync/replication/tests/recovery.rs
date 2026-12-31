use super::*;

#[test]
fn deletion_supersedes_an_unacknowledged_vehicle_cull() {
    for arq in [false, true] {
        let mut sync = parked_vehicle();
        sync.replication.update_settings(ReplicationSettings {
            arq,
            ..Default::default()
        });
        sync.route(1, &clone_wire(&[vehicle_position_update(Some(522))]))
            .unwrap();
        assert!(received(&mut sync, 2).contains(&WireRecord::Cull(2, 14)));
        sync.route(
            1,
            &clone_wire(&[ClientClone::Remove {
                object_id: 2,
                uniqifier: 14,
            }]),
        )
        .unwrap();
        assert!(received(&mut sync, 3).contains(&WireRecord::Remove(2, 14)));
        if !arq {
            sync.nack(2, &missing_frames(3, 3, 3));
        }
        assert!(received(&mut sync, 4).contains(&WireRecord::Remove(2, 14)));
    }
}

#[test]
fn distant_vehicle_reenters_scope_after_removal_ack() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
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
        519,
        false,
    );
    sync.frame(20, 40).unwrap();
    assert!(sync.players[&20].visible.contains_key(&25));

    set_position(
        &mut sync.entities.get_mut(&25).unwrap().tree,
        16,
        17,
        520,
        false,
    );
    sync.frame(20, 60).unwrap();
    assert!(sync.players[&20].visible.contains_key(&25));
    set_position(
        &mut sync.entities.get_mut(&25).unwrap().tree,
        16,
        17,
        521,
        false,
    );
    sync.frame(20, 80).unwrap();
    let removal = &sync.players[&20].pending_removals[&(25, 14)];
    assert!(removal.culled_type.is_some());
    assert_eq!(removal.last_sent, Some(3));

    let mut nak = rage_hash(b"gameStateNAck".iter().copied())
        .to_le_bytes()
        .to_vec();
    nak.push(9);
    for frame in [3_u64; 3] {
        nak.extend(frame.to_le_bytes());
    }
    assert!(sync.handle_nak(20, &nak));
    set_position(
        &mut sync.entities.get_mut(&25).unwrap().tree,
        16,
        17,
        519,
        false,
    );
    sync.frame(20, 100).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&25));
    assert_eq!(
        sync.players[&20].pending_removals[&(25, 14)].last_sent,
        Some(4)
    );
    sync.handle(
        20,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: 25,
            uniqifier: 14,
        }]),
        |_| false,
    );
    sync.frame(20, 120).unwrap();
    assert_eq!(sync.players[&20].visible[&25].create_frame, Some(5));
}

#[test]
fn a_player_who_returns_is_created_again_right_after_the_removal() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| true);
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    let place = |sync: &mut Replication, x| {
        set_position(
            &mut sync.entities.get_mut(&24).unwrap().tree,
            28,
            29,
            x,
            true,
        );
    };
    sync.big = true;
    for (id, name) in [(10, "a"), (20, "b")] {
        sync.names.insert(id, Arc::from(name));
    }
    set_position(
        &mut sync.entities.get_mut(&27).unwrap().tree,
        28,
        29,
        512,
        true,
    );
    place(&mut sync, 512);
    sync.frame(20, 20).unwrap();
    assert!(sync.players[&20].visible.contains_key(&24));
    place(&mut sync, 530);
    sync.frame(20, 40).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&24));
    place(&mut sync, 512);
    sync.frame(20, 60).unwrap();
    assert_eq!(sync.players[&20].visible[&24].create_frame, Some(3));
    for frame in 4..30 {
        let records: Vec<_> = sync
            .frame(20, frame * 20)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert!(!records.contains(&WireRecord::Cull(24, 14)));
    }
}

#[test]
fn a_player_is_never_removed_in_the_frame_that_creates_them_again() {
    for away in 1..40 {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| true);
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        sync.big = true;
        for (id, name) in [(10, "a"), (20, "b")] {
            sync.names.insert(id, Arc::from(name));
        }
        let place = |sync: &mut Replication, object, x| {
            let tree = &mut sync.entities.get_mut(&object).unwrap().tree;
            set_position(tree, 28, 29, x, true);
        };
        place(&mut sync, 27, 512);
        place(&mut sync, 24, 512);
        sync.frame(20, 20).unwrap();
        place(&mut sync, 24, 530);
        for frame in 0..away {
            sync.frame(20, 40 + frame * 20).unwrap();
        }
        place(&mut sync, 24, 512);
        let records: Vec<_> = sync
            .frame(20, 40 + away * 20)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert!(records.contains(&WireRecord::Create(24, 14)), "away {away}");
        assert!(!records.contains(&WireRecord::Cull(24, 14)), "away {away}");
    }
}

#[test]
fn creations_are_repeated_only_for_a_recipient_who_loses_packets() {
    for lossy in [false, true] {
        let mut sync = parked_vehicle();
        let mut created = Vec::new();
        for frame in 2..=260 {
            if lossy && frame == 10 {
                sync.nack(2, &missing_frames(8, 8, 8));
            }
            if received(&mut sync, frame).contains(&WireRecord::Create(2, 14)) {
                created.push(frame);
            }
        }
        assert_eq!(created.len(), if lossy { 2 } else { 0 }, "{created:?}");
    }
}

#[test]
fn recreate_nak_only_resets_the_target_recipient_clone() {
    let mut sync = Replication::default();
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| true);
    sync.handle(20, ClientPacket::Clones(vec![create(25)]), |_| true);
    sync.frame(20, 42).unwrap();
    assert_eq!(sync.players[&20].visible[&24].create_frame, Some(1));
    let mut nak = rage_hash(b"gameStateNAck".iter().copied())
        .to_le_bytes()
        .to_vec();
    nak.push(0xc);
    nak.extend(1_u64.to_le_bytes());
    nak.push(1);
    nak.extend(24_u16.to_le_bytes());
    assert!(!sync.handle_nak(10, &nak));
    assert!(sync.handle_nak(20, &nak));
    assert_eq!(sync.players[&20].visible[&24].create_frame, None);
    sync.frame(20, 43).unwrap();
    assert_eq!(sync.players[&20].visible[&24].create_frame, Some(2));
    let mut malformed = nak;
    malformed.push(0);
    assert!(!sync.handle_nak(20, &malformed));
}

fn wide_vehicle(object_id: u16) -> ClientClone {
    let mut bits = BitOutput::default();
    bits.write(13, 7_200);
    for byte in (0..900).map(|index| (index + usize::from(object_id)) & 255) {
        bits.write(8, byte);
    }
    bits.write(13, 5);
    bits.write(5, 0b11001);
    bits.write(24, 0);
    ClientClone::Create {
        object_id,
        uniqifier: 14,
        creation_token: 7,
        entity_type: 0,
        payload: bits.bytes,
    }
}

#[test]
fn recovers_lost_multipart_creates_and_updates_from_wire_reports() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    let mut owner_clones = vec![create(1)];
    owner_clones.extend((2..=5).map(wide_vehicle));
    sync.route(1, &clone_wire(&owner_clones)).unwrap();
    sync.route(2, &clone_wire(&[create(65)])).unwrap();
    for event in world.events() {
        if let WorldEvent::Creating(handle) = event {
            assert!(world.resolve_creation(handle, true));
        }
    }

    let fragments = sync.frame(2, 20).unwrap();
    assert!(fragments.len() >= 3);
    let packet_header = |packet: &[u8]| u64::from_le_bytes(packet[4..12].try_into().unwrap());
    assert_eq!(packet_header(&fragments[0]), 0x102);
    assert_eq!(packet_header(&fragments[2]), 0x106);
    let delivered: Vec<_> = fragments
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != 1)
        .flat_map(|(_, fragment)| outbound_records(fragment))
        .collect();
    let missed = outbound_records(&fragments[1]);
    assert!(
        missed
            .iter()
            .any(|record| matches!(record, WireRecord::Create(..)))
    );
    assert!(missed.iter().all(|record| !delivered.contains(record)));
    assert!(scope_events(&world).is_empty());
    sync.nack(2, &missing_frames(1, 1, 1));

    let mut old_ack = BitOutput::default();
    old_ack.write(3, 1);
    old_ack.write(13, 1);
    old_ack.write(16, 14);
    sync.route(2, &client_wire("netacks", old_ack));
    let retried: Vec<_> = sync
        .frame(2, 40)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect();
    assert!(missed.iter().all(|record| retried.contains(record)));
    assert!(retried.contains(&WireRecord::Create(1, 14)));
    assert!(scope_events(&world).is_empty());

    sync.route(
        1,
        &clone_wire(&[ClientClone::Sync {
            object_id: 1,
            uniqifier: 14,
            payload: client_update(0b10101),
        }]),
    )
    .unwrap();
    let missed_frame: Vec<_> = sync
        .frame(2, 60)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect();
    assert!(
        matches!(missed_frame.as_slice(), [WireRecord::Update(1, 14, 0, bytes)] if !bytes.is_empty())
    );
    assert!(
        sync.frame(2, 80)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .next()
            .is_none()
    );
    sync.nack(2, &missing_frames(4, 3, 3));
    let repaired: Vec<_> = sync
        .frame(2, 100)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect();
    assert_eq!(repaired, missed_frame);
    assert!(scope_events(&world).is_empty());
}

#[test]
fn recovers_a_lost_removal_before_reusing_the_network_id() {
    let mut sync = wire_pair(None);
    sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
        .unwrap();
    sync.route(2, &clone_wire(&[create(65)])).unwrap();
    assert!(
        sync.frame(2, 20)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .any(|record| record == WireRecord::Create(2, 14))
    );
    let mut replacement = land_entity(2, 0, 2);
    let ClientClone::Create { uniqifier, .. } = &mut replacement else {
        unreachable!()
    };
    *uniqifier = 99;
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Remove {
                object_id: 2,
                uniqifier: 14,
            },
            replacement,
        ]),
    )
    .unwrap();

    let missed_frame: Vec<_> = sync
        .frame(2, 40)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect();
    assert_eq!(missed_frame, [WireRecord::Remove(2, 14)]);
    assert!(
        sync.frame(2, 60)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .next()
            .is_none()
    );
    sync.nack(2, &missing_frames(3, 2, 2));
    let retry: Vec<_> = sync
        .frame(2, 80)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect();
    assert_eq!(retry, missed_frame);

    let mut received = Vec::new();
    for tick in 5..=18 {
        received.extend(
            sync.frame(2, tick * 20)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet)),
        );
    }
    assert_eq!(
        received,
        [WireRecord::Remove(2, 14), WireRecord::Create(2, 99)]
    );
    sync.nack(2, &missing_frames(18, 2, 2));
    assert!(
        sync.frame(2, 380)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .next()
            .is_none()
    );
}

#[test]
fn disconnect_releases_the_slot_without_a_scope_event_during_recovery() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    sync.replication.big = true;
    sync.set_player_name(1, "Player 1");
    sync.set_player_name(2, "Player 2");
    sync.route(1, &clone_wire(&[create(1)])).unwrap();
    sync.route(2, &clone_wire(&[create(65)])).unwrap();
    for event in world.events() {
        if let WorldEvent::Creating(handle) = event {
            assert!(world.resolve_creation(handle, true));
        }
    }
    sync.frame(2, 20).unwrap();
    assert_eq!(scope_events(&world), [(2, 1, true)]);
    sync.nack(2, &missing_frames(1, 1, 1));
    sync.remove_peer(1);
    assert!(scope_events(&world).is_empty());
    assert_eq!(
        slot_changes(&mut sync.replication, 2),
        [(1, 127, true), (1, 127, false)]
    );
}
