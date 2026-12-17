use super::*;

fn vehicle(id: u16, generation: u16) -> ClientClone {
    let mut record = land_entity(id, 0, 2);
    if let ClientClone::Create { uniqifier, .. } = &mut record {
        *uniqifier = generation;
    }
    record
}

fn remove(object_id: u16, uniqifier: u16) -> ClientClone {
    ClientClone::Remove {
        object_id,
        uniqifier,
    }
}

#[test]
fn delayed_removal_uses_the_objects_frame_and_allows_intervening_reuse() {
    for start in [10_u32, u32::MAX - 2] {
        let world = ScriptWorld::default();
        let mut sync = wire_pair(Some(&world));
        let packet =
            |offset, record| clone_wire(&[ClientClone::Frame(start.wrapping_add(offset)), record]);
        let first = packet(0, vehicle(2, 14));
        let delete = packet(2, remove(2, 14));
        sync.route(1, &first).unwrap();
        let original = world.entity_for_object(2).unwrap().handle;
        assert!(world.resolve_creation(original, true));
        sync.route(1, &packet(5, vehicle(3, 14))).unwrap();
        let ack = sync.route(1, &delete).unwrap();
        assert_eq!(&ack[4..12], &(u64::from(start + 2) << 8).to_le_bytes());
        assert!(world.entity_for_handle(original).is_none());
        assert!(!sync.replication.entities.contains_key(&2));
        assert!(world.entity_for_object(3).is_some());
        sync.route(1, &first).unwrap();
        assert!(world.entity_for_object(2).is_none());
        sync.route(1, &packet(3, vehicle(2, 15))).unwrap();
        let replacement = world.entity_for_object(2).unwrap().handle;
        assert_ne!(original, replacement);
        sync.route(1, &delete).unwrap();
        assert_eq!(world.entity_for_object(2).unwrap().handle, replacement);
        assert_eq!(
            sync.replication.players[&1].client_frame,
            Some(start.wrapping_add(5))
        );
    }
}

#[test]
fn a_delayed_batch_keeps_the_order_of_records_with_the_same_frame() {
    let mut sync = wire_pair(None);
    sync.route(1, &clone_wire(&[ClientClone::Frame(20), vehicle(3, 14)]))
        .unwrap();
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Frame(10),
            ClientClone::Timestamp(50),
            vehicle(2, 14),
            vehicle_position_update(Some(513)),
        ]),
    )
    .unwrap();
    let entity = &sync.replication.entities[&2];
    assert_eq!(entity.revision, 2);
    assert_eq!(entity.timestamp, 50);
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Frame(11),
            vehicle_position_update(Some(512)),
            remove(2, 14),
        ]),
    )
    .unwrap();
    assert!(!sync.replication.entities.contains_key(&2));
}

#[test]
fn delayed_transform_advances_only_its_own_vehicle() {
    let mut sync = parked_vehicle();
    let update = |frame, sector| {
        clone_wire(&[
            ClientClone::Frame(frame),
            ClientClone::Timestamp(frame * 10),
            vehicle_position_update(Some(sector)),
        ])
    };
    sync.route(1, &update(10, 512)).unwrap();
    let initial = sync.replication.entities[&2].position_3d().unwrap();
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Frame(15),
            ClientClone::Timestamp(150),
            vehicle(3, 14),
        ]),
    )
    .unwrap();
    let delayed = update(12, 513);
    sync.route(1, &delayed).unwrap();
    let entity = &sync.replication.entities[&2];
    let moved = entity.position_3d().unwrap();
    assert_ne!(initial, moved);
    assert_eq!(entity.timestamp, 120);
    let revision = entity.revision;
    sync.route(1, &update(11, 512)).unwrap();
    sync.route(1, &clone_wire(&[ClientClone::Frame(11), remove(2, 14)]))
        .unwrap();
    let entity = &sync.replication.entities[&2];
    assert_eq!(entity.position_3d().unwrap(), moved);
    assert_eq!(entity.revision, revision);
    assert_eq!(sync.replication.entities[&3].timestamp, 150);
    assert_eq!(sync.replication.players[&1].timestamp, 150);
    assert_eq!(sync.replication.players[&1].client_frame, Some(15));
}

#[test]
fn only_removals_newer_than_the_vehicle_update_reach_observers() {
    for arq in [false, true] {
        let mut sync = parked_vehicle();
        sync.replication.update_settings(ReplicationSettings {
            arq,
            ..Default::default()
        });
        sync.route(
            1,
            &clone_wire(&[ClientClone::Frame(12), vehicle_position_update(Some(513))]),
        )
        .unwrap();
        sync.route(1, &clone_wire(&[ClientClone::Frame(15), vehicle(3, 14)]))
            .unwrap();
        sync.route(1, &clone_wire(&[ClientClone::Frame(11), remove(2, 14)]))
            .unwrap();
        assert!(sync.replication.entities.contains_key(&2));
        sync.route(1, &clone_wire(&[ClientClone::Frame(13), remove(2, 14)]))
            .unwrap();
        let removal = WireRecord::Remove(2, 14);
        assert!(received(&mut sync, 2).contains(&removal));
        let retry = 2 + if arq { 1 } else { REMOVAL_RETRY_FRAMES };
        for frame in 3..retry {
            assert!(!received(&mut sync, frame).contains(&removal));
        }
        assert!(received(&mut sync, retry).contains(&removal));
        assert_eq!(
            sync.replication.players[&2].pending_removals[&(2, 14)].last_sent,
            Some(retry)
        );
        for generation in [15, 14] {
            let mut bits = BitOutput::default();
            bits.write(3, 3);
            bits.write(13, 2);
            bits.write(16, generation);
            sync.route(2, &client_wire("netacks", bits));
            assert_eq!(
                sync.replication.players[&2].pending_removals.is_empty(),
                generation == 14
            );
        }
    }
}

#[test]
fn replayed_takeover_cannot_reverse_a_return_transfer() {
    let mut sync = parked_vehicle();
    let transfer = |frame, client_id| {
        clone_wire(&[
            ClientClone::Frame(frame),
            ClientClone::Takeover {
                object_id: 2,
                client_id,
            },
        ])
    };
    let first = transfer(4000, 2);
    sync.route(1, &first).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 2);
    sync.route(2, &transfer(5, 1)).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 1);
    sync.route(1, &first).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 1);
    sync.route(1, &transfer(4001, 2)).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 2);
}

#[test]
fn delayed_removal_after_transfer_uses_the_recipient_frame_sequence() {
    let mut sync = parked_vehicle();
    sync.route(2, &clone_wire(&[ClientClone::Frame(4)]))
        .unwrap();
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Frame(4000),
            vehicle_position_update(Some(513)),
            ClientClone::Takeover {
                object_id: 2,
                client_id: 2,
            },
        ]),
    )
    .unwrap();
    sync.route(2, &clone_wire(&[ClientClone::Frame(4), remove(2, 14)]))
        .unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 2);
    sync.route(2, &clone_wire(&[ClientClone::Frame(10), vehicle(66, 14)]))
        .unwrap();
    sync.route(2, &clone_wire(&[ClientClone::Frame(3), remove(2, 14)]))
        .unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 2);
    sync.route(
        1,
        &clone_wire(&[ClientClone::Frame(4001), vehicle_position_update(Some(512))]),
    )
    .unwrap();
    sync.route(2, &clone_wire(&[ClientClone::Frame(6), remove(2, 14)]))
        .unwrap();
    assert!(!sync.replication.entities.contains_key(&2));
}

#[test]
fn delayed_create_cannot_revive_a_deleted_vehicle_or_block_other_ids() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    let first = clone_wire(&[ClientClone::Frame(u32::MAX - 1), vehicle(2, 14)]);
    sync.route(1, &first).unwrap();
    let original = world.entity_for_object(2).unwrap().handle;
    assert!(world.resolve_creation(original, true));
    sync.route(
        1,
        &clone_wire(&[ClientClone::Frame(u32::MAX), remove(2, 14)]),
    )
    .unwrap();
    assert!(world.entity_for_handle(original).is_none());
    let ack = sync.route(1, &first).unwrap();
    assert_eq!(&ack[4..12], &((u64::from(u32::MAX) - 1) << 8).to_le_bytes());
    assert!(world.entity_for_object(2).is_none());
    sync.route(
        1,
        &clone_wire(&[ClientClone::Frame(u32::MAX - 1), vehicle(3, 14)]),
    )
    .unwrap();
    assert!(world.entity_for_object(3).is_some());
    sync.route(1, &clone_wire(&[ClientClone::Frame(0), vehicle(2, 15)]))
        .unwrap();
    let replacement = world.entity_for_object(2).unwrap().handle;
    assert_ne!(original, replacement);
    sync.route(1, &first).unwrap();
    sync.route(1, &clone_wire(&[ClientClone::Frame(1), remove(2, 14)]))
        .unwrap();
    assert_eq!(world.entity_for_object(2).unwrap().handle, replacement);
}

#[test]
fn removal_before_create_is_scoped_to_the_session_and_object_grant() {
    let mut sync = wire_pair(None);
    let delayed = clone_wire(&[ClientClone::Frame(4), vehicle(2, 14)]);
    sync.route(1, &clone_wire(&[ClientClone::Frame(6), create(1)]))
        .unwrap();
    sync.route(
        1,
        &clone_wire(&[ClientClone::Frame(5), remove(2, 14), remove(65, 14)]),
    )
    .unwrap();
    sync.route(1, &clone_wire(&[ClientClone::Frame(3), remove(2, 13)]))
        .unwrap();
    assert_eq!(sync.replication.players[&1].removed_clones.len(), 1);
    sync.route(1, &delayed).unwrap();
    assert!(!sync.replication.entities.contains_key(&2));
    sync.route(2, &clone_wire(&[ClientClone::Frame(4), create(65)]))
        .unwrap();
    assert_eq!(sync.replication.entities[&65].owner, 2);
    sync.remove_peer(1);
    sync.add_peer(1);
    sync.grant(1, 64);
    sync.route(1, &delayed).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 1);
}

#[test]
fn same_frame_reuse_requires_a_new_generation() {
    let mut sync = wire_pair(None);
    let original = clone_wire(&[ClientClone::Frame(7), vehicle(2, 14)]);
    sync.route(1, &original).unwrap();
    sync.route(1, &clone_wire(&[ClientClone::Frame(7), remove(2, 14)]))
        .unwrap();
    sync.route(1, &original).unwrap();
    assert!(!sync.replication.entities.contains_key(&2));
    sync.route(1, &clone_wire(&[ClientClone::Frame(7), vehicle(2, 15)]))
        .unwrap();
    assert_eq!(sync.replication.entities[&2].uniqifier, 15);
    assert!(sync.replication.players[&1].removed_clones.is_empty());
}

#[test]
fn takeover_and_disconnect_skip_a_peer_without_a_live_player_clone() {
    let mut sync = parked_vehicle();
    sync.route(2, &clone_wire(&[remove(65, 14)])).unwrap();
    let transfer = ClientClone::Takeover {
        object_id: 2,
        client_id: 2,
    };
    sync.route(1, &clone_wire(&[transfer])).unwrap();
    assert_eq!(sync.replication.entities[&2].owner, 1);
    sync.remove_peer(1);
    assert!(!sync.replication.entities.contains_key(&2));
}

#[test]
fn stale_frame_cannot_advance_a_migrating_owners_timestamp() {
    let mut sync = parked_vehicle();
    sync.route(
        1,
        &clone_wire(&[ClientClone::Timestamp(50), ClientClone::Frame(10)]),
    )
    .unwrap();
    sync.route(
        1,
        &clone_wire(&[ClientClone::Timestamp(100), ClientClone::Frame(9)]),
    )
    .unwrap();
    sync.route(
        1,
        &clone_wire(&[
            ClientClone::Frame(11),
            ClientClone::Takeover {
                object_id: 2,
                client_id: 2,
            },
            vehicle_position_update(Some(513)),
        ]),
    )
    .unwrap();
    let entity = &sync.replication.entities[&2];
    assert_eq!(entity.owner, 2);
    assert_eq!(entity.timestamp, 50);
    sync.route(
        2,
        &clone_wire(&[
            ClientClone::Timestamp(51),
            vehicle_position_update(Some(512)),
        ]),
    )
    .unwrap();
    assert!(!sync.replication.entities[&2].needs_owner_update());
}

#[test]
fn ack_index_tracks_last_field_per_peer() {
    use ClientClone::{Frame, Timestamp};
    let mut sync = wire_pair(None);
    let mut header = |peer, records: &[ClientClone]| {
        let ack = sync.route(peer, &clone_wire(records)).unwrap();
        u64::from_le_bytes(ack[4..12].try_into().unwrap())
    };
    let max = u32::MAX;
    let actual = [
        header(1, &[Frame(100), Frame(101), Timestamp(1)]),
        header(1, &[Timestamp(2)]),
        header(2, &[Timestamp(1)]),
        header(1, &[Frame(99), Timestamp(3)]),
        header(1, &[Timestamp(4)]),
        header(2, &[Frame(max), Timestamp(2)]),
        header(2, &[Frame(max), Frame(0), Timestamp(3)]),
        header(2, &[Timestamp(4)]),
        header(2, &[Frame(0), Frame(1), Timestamp(5)]),
        header(2, &[Timestamp(6)]),
    ];
    let expected = [101, 101, 0, 99, 99, max, 0, 0, 1, 1];
    assert_eq!(actual, expected.map(|n| u64::from(n) << 8));
}
