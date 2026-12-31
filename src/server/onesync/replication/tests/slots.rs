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

#[test]
fn state_bag_scope_matches_a_check_of_every_bag() {
    for (big, fog) in [(true, false), (false, false), (false, true)] {
        let (mut sync, world) = big_world(8);
        sync.big = big;
        for owner in 1..=8 {
            let clones = vec![automobile(owner + 20, 1, 7, 0)];
            sync.handle(owner, ClientPacket::Clones(clones), |_| true)
                .unwrap();
            let handle = world.entity_for_object(owner + 20).unwrap().handle;
            assert!(world.resolve_creation(handle, true));
        }
        let names = (1..=28).flat_map(|id| [format!("player:{id}"), format!("entity:{id}")]);
        for name in names.chain(["global".to_owned()]) {
            world.set_state_bag(name.as_bytes(), b"key", &[1], true);
        }
        let mut sizes = BTreeSet::new();
        for step in 0..200_u16 {
            sync.settings.fog_of_war = false;
            world.set_player_bucket(step * 5 % 8 + 1, i32::from(step * 3 % 2));
            let player = step * 3 % 8 + 1;
            sync.frame(player, u64::from(step) * 20 + 20);
            let object = step * 7 % 8 + 21;
            if step % 3 == 0
                && let Some(owner) = sync.entities.get(&object).map(|entity| entity.owner)
            {
                sync.transfer_entity(owner, player, object);
            }
            if step == 150 {
                sync.remove_peer(4);
            }
            sync.settings.fog_of_war = fog;
            let holders = sync.bag_holders();
            let world = world.read();
            for (&id, client) in &sync.players {
                let in_scope = |object| {
                    world.entity_in_scope(object, world.player_bucket(id).unwrap_or_default())
                        && sync.entities.get(&object).is_some_and(|entity| {
                            (entity.owner == id && !entity.server_slot)
                                || client
                                    .visible
                                    .get(&object)
                                    .is_some_and(|record| record.create_frame.is_some())
                        })
                };
                let mut expected = vec![BagId::Global];
                expected.extend((1..=28).map(BagId::Player).filter(|bag| {
                    let BagId::Player(other) = *bag else {
                        return false;
                    };
                    other == id
                        || (!big && !fog)
                        || sync
                            .players
                            .get(&other)
                            .and_then(|state| state.entity_id)
                            .is_some_and(in_scope)
                }));
                expected.extend((1..=28).filter(|&id| in_scope(id)).map(BagId::Entity));
                expected.retain(|&bag| world.state_bags().contains(bag));
                let scope = sync.state_bag_scope(&holders, id, client, &world);
                assert!(scope == expected, "player {id} step {step}");
                sizes.insert(scope.len());
            }
        }
        assert!(sizes.len() > 3, "{sizes:?}");
    }
}
