use super::*;

#[test]
fn fixed_slots_only_receive_initial_player_bag_values_and_live_global_updates() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(1);
    assert!(world.set_state_bag(b"player:1", b"before", &[1], true));
    sync.add_peer(2);
    assert!(world.set_state_bag(b"player:1", b"after", &[2], true));
    assert!(
        sync.state_bag_updates(1, &mut SentBags::default())
            .is_empty()
    );
    let mut sent = SentBags::default();
    let mut initial = sync.state_bag_updates(2, &mut sent);
    assert_eq!(initial.len(), 1);
    assert!(initial[0].payload.ends_with(b"before\0\x01"));
    initial.pop().unwrap().mark_sent(&mut sent);
    assert!(world.set_state_bag(b"player:1", b"before", &[3], true));
    assert!(sync.state_bag_updates(2, &mut sent).is_empty());
    assert!(world.set_state_bag(b"global", b"live", &[4], true));
    assert_eq!(sync.state_bag_updates(2, &mut sent).len(), 1);
}

#[test]
fn big_mode_scopes_slots_per_recipient_and_keeps_them_through_naks() {
    let (mut sync, world) = big_world(3);
    world.set_player_bucket(1, 7);
    sync.frame(2, 20).unwrap();
    assert_eq!(slot_changes(&mut sync, 2), [(3, 127, true)]);
    world.set_player_bucket(1, 0);
    sync.frame(2, 40).unwrap();
    sync.frame(1, 40).unwrap();
    assert_eq!(slot_changes(&mut sync, 2), [(1, 126, true)]);
    assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true), (3, 126, true)]);
    assert!(sync.handle_nak(2, &missing_frames(2, 1, 2)));
    sync.frame(2, 60).unwrap();
    assert!(slot_changes(&mut sync, 2).is_empty());
    world.set_player_bucket(3, 7);
    sync.frame(2, 80).unwrap();
    assert_eq!(slot_changes(&mut sync, 2), [(3, 127, false)]);
    world.set_player_bucket(3, 0);
    sync.frame(2, 100).unwrap();
    assert!(slot_changes(&mut sync, 2).is_empty());
    sync.handle(
        2,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: 3,
            uniqifier: 14,
        }]),
        |_| false,
    );
    sync.frame(2, 120).unwrap();
    assert_eq!(slot_changes(&mut sync, 2), [(3, 127, true)]);
    sync.remove_peer(3);
    assert_eq!(slot_changes(&mut sync, 2), [(3, 127, false)]);
    assert_eq!(slot_changes(&mut sync, 1), [(3, 126, false)]);
    sync.frame(2, 140).unwrap();
    assert!(slot_changes(&mut sync, 2).is_empty());
}

#[test]
fn big_mode_reuses_only_vacant_slots_and_skips_the_reserved_slot() {
    let (mut sync, world) = big_world(130);
    for frame in 1..=9 {
        sync.frame(1, frame * 20).unwrap();
    }
    let changes = slot_changes(&mut sync, 1);
    let slots: Vec<_> = changes.iter().map(|&(_, slot, _)| slot).collect();
    assert_eq!(
        slots,
        (0..128)
            .rev()
            .filter(|&slot| slot != 31)
            .collect::<Vec<_>>()
    );
    assert_eq!(sync.players[&1].visible.len(), 127);
    world.set_player_bucket(2, 4);
    sync.frame(1, 200).unwrap();
    assert_eq!(
        slot_changes(&mut sync, 1),
        [(2, 127, false), (129, 127, true)]
    );
    assert_eq!(sync.players[&1].visible.len(), 127);
    assert!(!sync.players[&1].visible.contains_key(&130));
}

#[test]
fn big_mode_culls_distant_players() {
    let (mut sync, _world) = big_world(2);
    sync.frame(1, 20).unwrap();
    assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true)]);
    set_position(
        &mut sync.entities.get_mut(&2).unwrap().tree,
        28,
        29,
        540,
        true,
    );
    sync.frame(1, 40).unwrap();
    assert_eq!(slot_changes(&mut sync, 1), [(2, 127, false)]);
}

#[test]
#[ignore = "simulates 1000 player clones and builds one frame per observer"]
fn big_mode_thousand_player_replication() {
    let (mut sync, world) = big_world(1000);
    for id in 1..=1000 {
        world.set_player_bucket(id, i32::from((id - 1) / 10));
    }
    while !world.events().is_empty() {}
    for id in 1..=1000 {
        let frame = sync.frame(id, 20).unwrap();
        let start = (id - 1) / 10 * 10 + 1;
        let expected: Vec<_> = (start..start + 10).filter(|other| *other != id).collect();
        let changes = slot_changes(&mut sync, id);
        assert_eq!(
            changes.iter().map(|change| change.0).collect::<Vec<_>>(),
            expected
        );
        let creates: Vec<_> = frame
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .filter_map(|record| {
                if let WireRecord::Create(object, _) = record {
                    Some(object)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(creates, expected);
        let scopes = scope_events(&world);
        assert_eq!(
            scopes,
            expected
                .iter()
                .map(|&other| (id, other, true))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn closer_players_replace_distant_slots_only_when_full() {
    let (mut sync, _world) = big_world(129);
    for frame in 1..=9 {
        sync.frame(1, frame * 20).unwrap();
    }
    assert_eq!(slot_changes(&mut sync, 1).len(), 127);
    set_position(
        &mut sync.entities.get_mut(&2).unwrap().tree,
        28,
        29,
        513,
        true,
    );
    sync.frame(1, 200).unwrap();
    assert_eq!(
        slot_changes(&mut sync, 1),
        [(2, 127, false), (129, 127, true)]
    );
    sync.frame(1, 220).unwrap();
    assert!(slot_changes(&mut sync, 1).is_empty());
}
