use super::*;

#[test]
fn early_owner_sync_does_not_consume_the_handoff_or_its_retry() {
    for arq in [false, true] {
        let mut sync = parked_vehicle();
        sync.replication.update_settings(ReplicationSettings {
            arq,
            ..Default::default()
        });
        received(&mut sync, 2);
        assert_eq!(sync.replication.transfer_entity(1, 2, 2), [(2, 2)]);
        sync.replication.handle(
            2,
            ClientPacket::Clones(vec![vehicle_position_update(Some(513))]),
            |_| true,
        );
        assert!(!sync.replication.entities[&2].awaiting_owner);
        let notice = WireRecord::Update(2, 14, 0, Vec::new());
        assert!(received(&mut sync, 3).contains(&notice));
        if arq {
            sync.ack(2, &frame_ack(2, &[], &[]));
            assert!(sync.replication.players[&2].visible[&2].owner_notice);
            sync.ack(2, &frame_ack(3, &[2], &[]));
        } else {
            sync.nack(2, &missing_frames(3, 3, 3));
        }
        assert!(received(&mut sync, 4).contains(&notice));
        if arq {
            sync.ack(2, &frame_ack(4, &[], &[]));
        }
        for n in 5..20 {
            assert!(!received(&mut sync, n).contains(&notice));
        }
    }
}

#[test]
fn previous_owner_may_finish_an_update_for_one_second_but_cannot_reclaim_or_remove() {
    let mut sync = parked_vehicle();
    let replication = &mut sync.replication;
    assert_eq!(replication.transfer_entity(1, 2, 2), [(2, 2)]);
    let entity = &replication.entities[&2];
    let first = entity.position_3d().unwrap();
    let revision = entity.revision;
    let limit = entity.previous_owner.as_ref().unwrap().migrated_at + PREVIOUS_OWNER_MILLIS;
    replication
        .handle_clones(
            1,
            vec![
                ClientClone::Frame(12),
                ClientClone::Timestamp(50),
                vehicle_position_update(Some(513)),
                ClientClone::Remove {
                    object_id: 2,
                    uniqifier: 14,
                },
                ClientClone::Takeover {
                    object_id: 2,
                    client_id: 1,
                },
            ],
            |_| false,
            limit,
        )
        .unwrap();
    let entity = &replication.entities[&2];
    assert_eq!(entity.owner, 2);
    assert!(entity.awaiting_owner);
    assert_eq!(entity.revision, revision + 1);
    assert_ne!(entity.position_3d().unwrap(), first);
    assert_eq!(entity.last_received, limit);
    replication
        .handle_clones(
            1,
            vec![vehicle_position_update(Some(512))],
            |_| false,
            limit + 1,
        )
        .unwrap();
    assert_eq!(replication.entities[&2].revision, revision + 1);
    assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, Vec::new())));
    sync.replication
        .handle_clones(
            2,
            vec![
                ClientClone::Timestamp(51),
                vehicle_position_update(Some(512)),
            ],
            |_| true,
            limit + 2,
        )
        .unwrap();
    let entity = &sync.replication.entities[&2];
    assert!(!entity.needs_owner_update());
    assert_eq!(entity.position_3d().unwrap(), first);
    assert!(
        !received(&mut sync, 3)
            .iter()
            .any(|r| matches!(r, WireRecord::Update(2, ..)))
    );
}

#[test]
fn an_empty_or_invalid_vehicle_update_does_not_close_the_handoff_window() {
    let mut sync = parked_vehicle();
    let replication = &mut sync.replication;
    assert_eq!(replication.transfer_entity(1, 2, 2), [(2, 2)]);
    let entity = &replication.entities[&2];
    let start = entity.previous_owner.as_ref().unwrap().migrated_at;
    let first = entity.position_3d().unwrap();
    for payload in [vec![], vec![0xff]] {
        replication
            .handle_clones(
                2,
                vec![ClientClone::Sync {
                    object_id: 2,
                    uniqifier: 14,
                    payload,
                }],
                |_| true,
                start + 10,
            )
            .unwrap();
    }
    replication
        .handle_clones(
            1,
            vec![vehicle_position_update(Some(513))],
            |_| false,
            start + 30,
        )
        .unwrap();
    assert_ne!(replication.entities[&2].position_3d().unwrap(), first);
    replication
        .handle_clones(
            2,
            vec![vehicle_position_update(Some(512))],
            |_| true,
            start + 40,
        )
        .unwrap();
    replication
        .handle_clones(
            1,
            vec![vehicle_position_update(Some(514))],
            |_| false,
            start + 50,
        )
        .unwrap();
    assert_eq!(replication.entities[&2].position_3d().unwrap(), first);
    assert_eq!(replication.entities[&2].owner, 2);
}

#[test]
fn previous_owner_reports_require_live_visibility_generation_and_unchanged_session() {
    let mut sync = parked_vehicle();
    let replication = &mut sync.replication;
    assert_eq!(replication.transfer_entity(1, 2, 2), [(2, 2)]);
    let entity = &replication.entities[&2];
    let now = entity.previous_owner.as_ref().unwrap().migrated_at;
    let revision = entity.revision;
    let mut wrong = vehicle_position_update(Some(513));
    if let ClientClone::Sync { uniqifier, .. } = &mut wrong {
        *uniqifier += 1;
    }
    let invalid = ClientClone::Sync {
        object_id: 2,
        uniqifier: 14,
        payload: vec![0xff],
    };
    replication
        .handle_clones(
            1,
            vec![ClientClone::Frame(15), wrong, invalid],
            |_| false,
            now,
        )
        .unwrap();
    replication
        .handle_clones(
            1,
            vec![ClientClone::Frame(14), vehicle_position_update(Some(513))],
            |_| false,
            now,
        )
        .unwrap();
    assert_eq!(replication.entities[&2].revision, revision);
    assert!(
        replication.entities[&2]
            .previous_owner
            .as_ref()
            .unwrap()
            .last_update
            .is_none()
    );
    replication
        .players
        .get_mut(&1)
        .unwrap()
        .queue_removal(2, 14, Some(0));
    replication
        .handle_clones(1, vec![vehicle_position_update(Some(513))], |_| false, now)
        .unwrap();
    assert_eq!(replication.entities[&2].revision, revision);
    replication.remove_peer(1);
    replication.add_peer(1);
    assert!(replication.entities[&2].previous_owner.is_none());
    replication
        .handle_clones(1, vec![vehicle_position_update(Some(513))], |_| false, now)
        .unwrap();
    assert_eq!(replication.entities[&2].revision, revision);
}

#[test]
fn parked_vehicle_follows_the_new_owners_first_transform_after_scope_exit() {
    for (sector, expected) in [(512, 2), (522, 1)] {
        let mut sync = parked_vehicle();
        received(&mut sync, 2);
        set_position(
            &mut sync.replication.entities.get_mut(&1).unwrap().tree,
            28,
            29,
            522,
            true,
        );
        let now = sync.replication.entities[&2].last_received + 1;
        sync.process_world(now);
        assert_eq!(sync.replication.entities[&2].owner, 2);
        let removal = sync.frame(1, 180).unwrap();
        assert!(
            removal
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .any(|record| record == WireRecord::Cull(2, 14))
        );
        let handoff = WireRecord::Update(2, 14, 0, Vec::new());
        assert!(received(&mut sync, 3).contains(&handoff));
        sync.nack(2, &missing_frames(3, 3, 3));
        assert!(received(&mut sync, 4).contains(&handoff));
        sync.route(2, &clone_wire(&[vehicle_position_update(Some(sector))]))
            .unwrap();
        sync.process_world(now + 1);
        assert_eq!(sync.replication.entities[&2].owner, expected);
        assert!(sync.objects.lock().unwrap().owns(expected, 2));
        let next = sync.frame(1, 240).unwrap();
        assert_eq!(
            next.iter()
                .flat_map(|packet| outbound_records(packet))
                .any(|record| record == WireRecord::Create(2, 14)),
            expected == 1
        );
    }
}

#[test]
fn force_migration_reassigns_stale_clones_before_owner_leaves_scope() {
    for (big, enabled) in [
        (false, b"true".as_slice()),
        (false, b"false"),
        (true, b"false"),
    ] {
        let mut sync = wire_pair(None);
        sync.replication.big = big;
        sync.set_player_name(1, "Player 1");
        sync.set_player_name(2, "Player 2");
        StartupState::write(&sync.state).set_convar(b"onesync_forceMigration", enabled);
        sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
            .unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        for (id, sector_node, offset_node, sector, player) in [
            (1, 28, 29, 515, true),
            (2, 16, 17, 513, false),
            (65, 28, 29, 513, true),
        ] {
            set_position(
                &mut sync.replication.entities.get_mut(&id).unwrap().tree,
                sector_node,
                offset_node,
                sector,
                player,
            );
        }
        let stale = sync.replication.entities[&2].last_received + STALE_OWNER_MILLIS;
        sync.frame(2, stale - 20).unwrap();
        sync.refresh_settings();
        sync.process_world(stale);
        assert_eq!(sync.replication.entities[&2].owner, 1);
        sync.process_world(stale + 1);
        assert_eq!(
            sync.replication.entities[&2].owner,
            if big || enabled == b"true" { 2 } else { 1 }
        );

        set_position(
            &mut sync.replication.entities.get_mut(&1).unwrap().tree,
            28,
            29,
            522,
            true,
        );
        sync.process_world(stale + 2);
        assert_eq!(sync.replication.entities[&2].owner, 2);
        assert!(sync.objects.lock().unwrap().owns(2, 2));
    }
}
