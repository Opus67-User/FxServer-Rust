use super::*;
use std::fs;

mod profile;

fn wall(x: f32, top: f32, material: u8, flags: u16) -> Vec<u8> {
    let a = [x, -2.0, 90.0];
    let b = [x, 2.0, 90.0];
    let c = [x, 2.0, top];
    let d = [x, -2.0, top];
    let mut records = Vec::new();
    for triangle in [[a, b, c], [c, d, a]] {
        records.extend([material, 0]);
        records.extend(flags.to_le_bytes());
        for value in triangle.into_iter().flatten() {
            records.extend(value.to_le_bytes());
        }
    }
    records
}

fn profile(records: &[u8]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let mut file = b"FXLOS001".to_vec();
    file.extend(((records.len() / 40) as u32).to_le_bytes());
    file.extend(records);
    fs::write(root.path().join("fog-of-war.bin"), file).unwrap();
    root
}

fn profiles(records: &[u8]) -> [tempfile::TempDir; 2] {
    let raw = profile(records);
    let packed = tempfile::tempdir().unwrap();
    collision::pack_fog_of_war(
        &raw.path().join("fog-of-war.bin"),
        &packed.path().join("fog-of-war.bin"),
    )
    .unwrap();
    [raw, packed]
}

#[test]
fn collision_materials_distinguish_visibility_from_bullet_penetration() {
    let observer = [0.0, 0.0, 94.0];
    let target = [54.0, 0.0, 94.0];
    for (material, flags, visible) in [
        (1, 0, false),
        (1, 4, true),
        (1, 8, false),
        (61, 0, true),
        (64, 0, true),
        (89, 0, true),
        (112, 0, true),
        (113, 0, true),
        (114, 0, false),
        (115, 0, true),
        (122, 0, true),
        (255, 0, true),
    ] {
        for root in profiles(&wall(27.0, 97.0, material, flags)) {
            let map = collision::CollisionMap::load(root.path()).unwrap();
            assert_eq!(
                map.visible(observer, target),
                visible,
                "material {material}"
            );
            assert_eq!(map.visible(target, observer), visible);
        }
    }
}

#[test]
fn partial_cover_and_open_edges_are_visible_but_glass_does_not_cancel_a_wall() {
    let mut records = wall(10.0, 94.5, 1, 0);
    records.extend(wall(20.0, 96.0, 113, 0));
    for i in 0..27 {
        records.extend(wall(40.0 + 2.0 * i as f32, 96.0, 13, 0));
    }
    let root = profile(&records);
    let map = collision::CollisionMap::load(root.path()).unwrap();
    assert!(map.visible([0.0, 0.0, 94.0], [30.0, 0.0, 94.0]));
    assert!(map.visible([35.0, 1.99, 94.0], [45.0, 1.99, 94.0]));
    assert!(!map.visible([0.0, 0.0, 94.0], [60.0, 0.0, 94.0]));
    assert!(!map.visible([87.0, 0.0, 94.0], [91.0, 0.0, 94.0]));
    assert!(map.visible([95.0, 0.0, 94.0], [99.0, 0.0, 94.0]));
    assert!(map.visible([35.0, 0.0, 94.0], [35.0, 0.0, 94.0]));
}

#[test]
fn invalid_collision_maps_are_rejected_before_serving_players() {
    for data in [vec![], vec![0; 41], wall(f32::NAN, 1.0, 1, 0)] {
        let root = profile(&data);
        assert!(collision::CollisionMap::load(root.path()).is_err());
    }
    let root = tempfile::tempdir().unwrap();
    assert!(collision::CollisionMap::load(root.path()).is_err());
    fs::write(root.path().join("fog-of-war.bin"), [0; 52]).unwrap();
    assert!(collision::CollisionMap::load(root.path()).is_err());
}

#[test]
fn enabling_without_a_loaded_map_cannot_hide_everyone() {
    let root = tempfile::tempdir().unwrap();
    let mut sync = OneSync::for_test(2);
    {
        let mut state = StartupState::write(&sync.state);
        state.server_root = root.path().to_owned();
        state.set_convar(b"sv_enableFogOfWar", b"true");
        assert!(sync.replication.initialize_settings(&state).is_err());
    }
    sync.refresh_settings();
    assert!(!sync.replication.settings.fog_of_war);
    assert_eq!(
        StartupState::read(&sync.state).text_convar("sv_enableFogOfWar"),
        "false"
    );
}

#[test]
fn indexed_visibility_is_per_observer_and_does_not_override_buckets_or_distance() {
    let root = profile(&wall(27.0, 98.0, 1, 0));
    let (mut sync, world) = big_world(128);
    sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
    sync.settings.fog_of_war = true;
    for (id, sector) in [(2, 513), (3, 513), (4, 514), (5, 530)] {
        set_position(
            &mut sync.entities.get_mut(&id).unwrap().tree,
            28,
            29,
            sector,
            true,
        );
    }
    world.set_player_bucket(4, 7);
    let index = sync.spatial_index().unwrap();
    for id in [1, 3] {
        sync.frame_for_tick(id, 50, None, &BTreeSet::new(), Some(&index))
            .unwrap();
    }
    assert!(!sync.player_relevant_to(2, 1));
    assert!(sync.player_relevant_to(2, 3));
    assert!(!sync.player_relevant_to(4, 3));
    assert!(!sync.player_relevant_to(5, 3));
}

fn position(id: u16, sector: usize) -> ClientClone {
    let mut tree = SyncTree::empty(&PLAYER_TREE);
    set_position(&mut tree, 28, 29, sector, true);
    let mut bits = BitOutput::default();
    bits.write(1, 1);
    emit_client_update(tree.schema, &mut bits, &tree.nodes, true);
    ClientClone::Sync {
        object_id: id,
        uniqifier: 14,
        payload: bits.bytes,
    }
}

fn acknowledge(sync: &mut OneSync, kind: usize) {
    let mut bits = BitOutput::default();
    bits.write(3, kind);
    bits.write(13, 1);
    bits.write(16, 14);
    sync.route(2, &client_wire("netacks", bits));
}

#[test]
fn hidden_players_stop_streaming_and_reenter_after_the_removal_ack() {
    for root in profiles(&wall(27.0, 98.0, 1, 0)) {
        verify_scope_transitions(&root);
    }
}

fn verify_scope_transitions(root: &tempfile::TempDir) {
    for big in [false, true] {
        for arq in [false, true] {
            let mut sync = OneSync::for_test(2);
            let world = sync.create_script_world();
            if big {
                sync.enable_big_for_test();
            }
            {
                let mut state = StartupState::write(&sync.state);
                state.server_root = root.path().to_owned();
                state.set_convar(b"sv_enableFogOfWar", b"1");
                state.set_convar(b"onesync_distanceCulling", b"0");
                state.set_convar(b"onesync_automaticResend", arq.to_string().as_bytes());
            }
            sync.replication
                .initialize_settings(&StartupState::read(&sync.state))
                .unwrap();
            for (peer, id) in [(1, 1), (2, 65)] {
                sync.add_peer(peer);
                sync.set_player_name(peer, &format!("Player {peer}"));
                sync.grant(peer, 64);
                sync.route(peer, &clone_wire(&[create(id)])).unwrap();
                let handle = world.entity_for_object(id).unwrap().handle;
                assert!(world.resolve_creation(handle, true));
                if peer == 1 {
                    assert!(world.set_state_bag(b"player:1", b"key", &[1], true));
                    assert!(world.set_state_bag(b"entity:1", b"key", &[1], true));
                }
            }
            let mut sent = SentBags::default();
            assert!(received(&mut sync, 1).is_empty());
            sync.route(2, &clone_wire(&[position(65, 512)])).unwrap();
            sync.route(1, &clone_wire(&[position(1, 513)])).unwrap();
            assert!(received(&mut sync, 2).is_empty());
            assert!(sync.state_bag_updates(2, &mut sent).is_empty());
            assert!(!sync.game_event_in_scope(1, 2));
            assert!(!sync.pistol_impact_in_scope(1, 2));
            assert!(slot_changes(&mut sync.replication, 2).is_empty());
            sync.route(1, &clone_wire(&[position(1, 512)])).unwrap();
            assert!(received(&mut sync, 3).contains(&WireRecord::Create(1, 14)));
            acknowledge(&mut sync, 1);
            assert!(sync.game_event_in_scope(1, 2));
            assert!(sync.pistol_impact_in_scope(1, 2));
            let updates = sync.state_bag_updates(2, &mut sent);
            assert_eq!(updates.len(), 2);
            for update in updates {
                update.mark_sent(&mut sent);
            }
            sync.route(1, &clone_wire(&[position(1, 513)])).unwrap();
            assert_eq!(received(&mut sync, 4), [WireRecord::Cull(1, 14)]);
            assert!(!sync.game_event_in_scope(1, 2));
            assert!(!sync.pistol_impact_in_scope(1, 2));
            assert!(world.set_state_bag(b"entity:1", b"key", &[2], true));
            assert!(sync.state_bag_updates(2, &mut sent).is_empty());
            assert!(world.player_ped(1).is_some());
            StartupState::write(&sync.state).set_convar(b"sv_enableFogOfWar", b"false");
            sync.refresh_settings();
            assert!(
                received(&mut sync, 5)
                    .iter()
                    .all(|r| matches!(r, WireRecord::Cull(1, 14)))
            );
            acknowledge(&mut sync, 3);
            assert!(received(&mut sync, 6).contains(&WireRecord::Create(1, 14)));
            acknowledge(&mut sync, 1);
            assert!(sync.game_event_in_scope(1, 2));
            assert_eq!(sync.state_bag_updates(2, &mut sent).len(), 2);
            if big {
                assert_eq!(
                    slot_changes(&mut sync.replication, 2),
                    [(1, 127, true), (1, 127, false), (1, 127, true)]
                );
                assert_eq!(
                    scope_events(&world),
                    [(2, 1, true), (2, 1, false), (2, 1, true)]
                );
            }
        }
    }
}
