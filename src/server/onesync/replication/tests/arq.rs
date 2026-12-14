use super::*;

fn arq_pair() -> OneSync {
    let mut sync = wire_pair(None);
    assert!(!sync.arq());
    StartupState::write(&sync.state).set_convar(b"onesync_automaticResend", b"1");
    assert!(sync.refresh_settings());
    sync.route(
        1,
        &clone_wire(&[
            create(1),
            ClientClone::Sync {
                object_id: 1,
                uniqifier: 14,
                payload: client_update(0b00011),
            },
        ]),
    )
    .unwrap();
    sync.route(2, &clone_wire(&[create(65)])).unwrap();
    sync
}

fn object_ack(sync: &mut OneSync, kind: usize, uniqifier: usize) {
    let mut bits = BitOutput::default();
    bits.write(3, kind);
    bits.write(13, 1);
    bits.write(16, uniqifier);
    sync.route(2, &client_wire("netacks", bits));
}

#[test]
fn arq_retries_depend_on_elapsed_time_instead_of_poll_count() {
    let mut sync = arq_pair();
    let send = |sync: &mut OneSync, now| {
        sync.frame(2, now)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect::<Vec<_>>()
    };
    let first = send(&mut sync, 100);
    assert!(first.contains(&WireRecord::Create(1, 14)));
    for now in 101..150 {
        assert!(send(&mut sync, now).is_empty());
    }
    assert_eq!(send(&mut sync, 150), first);
    object_ack(&mut sync, 1, 14);
    let update = send(&mut sync, 151);
    assert!(!update.is_empty());
    assert!(send(&mut sync, 200).is_empty());
    assert_eq!(send(&mut sync, 201), update);
    sync.route(
        1,
        &clone_wire(&[ClientClone::Remove {
            object_id: 1,
            uniqifier: 14,
        }]),
    )
    .unwrap();
    assert_eq!(send(&mut sync, 202), [WireRecord::Remove(1, 14)]);
    assert!(send(&mut sync, 251).is_empty());
    assert_eq!(send(&mut sync, 252), [WireRecord::Remove(1, 14)]);
}

#[test]
fn arq_retries_creates_updates_and_removals_until_the_matching_ack() {
    let mut sync = arq_pair();
    let initial = received(&mut sync, 1);
    assert!(initial.contains(&WireRecord::Create(1, 14)));
    sync.ack(2, &frame_ack(1, &[], &[]));
    object_ack(&mut sync, 1, 15);
    sync.nack(2, &missing_frames(1, 1, 1));
    for n in 2..11 {
        assert_eq!(received(&mut sync, n), initial);
    }
    assert_eq!(received(&mut sync, 11), initial);
    object_ack(&mut sync, 1, 14);
    let update = received(&mut sync, 12);
    assert!(matches!(
        update.as_slice(),
        [WireRecord::Update(1, 14, 0, _)]
    ));
    sync.ack(1, &frame_ack(12, &[], &[]));
    for n in 13..22 {
        assert_eq!(received(&mut sync, n), update);
    }
    assert_eq!(received(&mut sync, 22), update);
    sync.ack(2, &frame_ack(12, &[], &[]));
    for n in 23..35 {
        assert!(received(&mut sync, n).is_empty());
    }
    sync.route(
        1,
        &clone_wire(&[ClientClone::Remove {
            object_id: 1,
            uniqifier: 14,
        }]),
    )
    .unwrap();
    for n in 35..=53 {
        let records = received(&mut sync, n);
        assert_eq!(records, [WireRecord::Remove(1, 14)]);
        sync.ack(2, &frame_ack(n, &[], &[]));
        object_ack(&mut sync, 3, 15);
    }
    object_ack(&mut sync, 3, 14);
    for n in 54..65 {
        assert!(received(&mut sync, n).is_empty());
    }
}

#[test]
fn arq_rejects_malformed_and_stale_reports_and_recovers_full_state() {
    let mut sync = arq_pair();
    let initial = received(&mut sync, 1);
    object_ack(&mut sync, 1, 14);
    let update = received(&mut sync, 2);
    let report = frame_ack(2, &[1], &[]);
    for end in 0..report.len() {
        assert!(!sync.replication.handle_ack(2, &report[..end]));
    }
    let mut trailing = report.clone();
    trailing.push(0);
    assert!(!sync.replication.handle_ack(2, &trailing));
    assert!(!sync.replication.handle_ack(2, &frame_ack(3, &[], &[1])));
    assert!(sync.replication.handle_ack(2, &report));
    assert!(!sync.replication.handle_ack(2, &report));
    assert_eq!(received(&mut sync, 3), update);
    sync.ack(2, &frame_ack(1, &[], &[1]));
    sync.route(
        1,
        &clone_wire(&[ClientClone::Sync {
            object_id: 1,
            uniqifier: 14,
            payload: client_update(0b10101),
        }]),
    )
    .unwrap();
    let changed = received(&mut sync, 4);
    assert!(matches!(
        changed.as_slice(),
        [WireRecord::Update(1, 14, 0, _)]
    ));
    assert_ne!(changed, update);
    sync.ack(2, &frame_ack(3, &[], &[]));
    for n in 5..14 {
        assert!(matches!(
            received(&mut sync, n).as_slice(),
            [WireRecord::Update(1, 14, 3, _)]
        ));
    }
    assert!(matches!(
        received(&mut sync, 14).as_slice(),
        [WireRecord::Update(1, 14, 3, _)]
    ));
    sync.ack(2, &frame_ack(14, &[], &[1]));
    assert!(received(&mut sync, 15).contains(&initial[0]));
    StartupState::write(&sync.state).set_convar(b"onesync_automaticResend", b"false");
    assert!(sync.refresh_settings());
    assert!(!sync.replication.handle_ack(2, &frame_ack(15, &[], &[])));
    assert!(received(&mut sync, 16).contains(&WireRecord::Create(1, 14)));
    sync.nack(2, &missing_frames(16, 16, 16));
    assert!(received(&mut sync, 17).contains(&WireRecord::Create(1, 14)));
}

#[test]
fn arq_uses_the_acknowledged_revision_even_when_updates_arrive_out_of_order() {
    let mut sync = arq_pair();
    let change = |sync: &mut OneSync, value| {
        sync.route(
            1,
            &clone_wire(&[ClientClone::Sync {
                object_id: 1,
                uniqifier: 14,
                payload: client_update(value),
            }]),
        )
        .unwrap();
    };
    received(&mut sync, 1);
    object_ack(&mut sync, 1, 14);
    assert!(matches!(
        received(&mut sync, 2).as_slice(),
        [WireRecord::Update(1, 14, 0, _)]
    ));
    change(&mut sync, 2);
    assert!(matches!(
        received(&mut sync, 3).as_slice(),
        [WireRecord::Update(1, 14, 0, _)]
    ));
    sync.ack(2, &frame_ack(2, &[], &[]));
    change(&mut sync, 3);
    assert!(matches!(
        received(&mut sync, 4).as_slice(),
        [WireRecord::Update(1, 14, 2, _)]
    ));
    sync.ack(2, &frame_ack(4, &[], &[]));
    sync.ack(2, &frame_ack(3, &[], &[1]));
    change(&mut sync, 4);
    assert!(matches!(
        received(&mut sync, 5).as_slice(),
        [WireRecord::Update(1, 14, 4, _)]
    ));
    sync.ack(2, &frame_ack(5, &[1], &[]));
    assert!(matches!(
        received(&mut sync, 6).as_slice(),
        [WireRecord::Update(1, 14, 0, _)]
    ));
}

#[test]
fn arq_old_generation_and_pre_migration_reports_do_not_confirm_a_new_baseline() {
    let mut sync = arq_pair();
    received(&mut sync, 1);
    object_ack(&mut sync, 1, 14);
    received(&mut sync, 2);
    let player = sync.replication.players.get_mut(&2).unwrap();
    player.visible.get_mut(&1).unwrap().uniqifier = 15;
    sync.ack(2, &frame_ack(2, &[], &[1]));
    let known = &sync.replication.players[&2].visible[&1];
    assert_eq!(known.create_frame, Some(1));
    assert_eq!(known.acknowledged_revision, None);

    let mut car = parked_vehicle();
    car.replication.update_settings(ReplicationSettings {
        arq: true,
        ..Default::default()
    });
    received(&mut car, 2);
    assert_eq!(car.replication.transfer_entity(1, 2, 2), [(2, 2)]);
    assert!(
        matches!(received(&mut car, 3).iter().find(|row| matches!(row, WireRecord::Update(2, ..))),
            Some(WireRecord::Update(2, 14, 0, data)) if data.is_empty())
    );
    assert!(car.replication.handle_ack(2, &frame_ack(2, &[], &[2])));
    let known = &car.replication.players[&2].visible[&2];
    assert_eq!(known.create_frame, Some(1));
    assert_eq!(known.acknowledged_revision, None);
}

#[test]
fn arq_expires_old_frames_and_keeps_scope_stable_on_retries() {
    let (mut sync, world) = big_world(2);
    sync.update_settings(ReplicationSettings {
        arq: true,
        ..Default::default()
    });
    for frame in 1..=ARQ_HISTORY_FRAMES + 1 {
        sync.frame(1, frame * 60).unwrap();
    }
    assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true)]);
    assert_eq!(scope_events(&world), [(1, 2, true)]);
    assert!(!sync.handle_ack(1, &frame_ack(1, &[], &[])));
    assert!(sync.handle_ack(1, &frame_ack(11, &[], &[])));
}
