use super::*;
use crate::server::onesync::state_bags::ingress::StateBagPacket;

#[test]
fn clear_area_preserves_players_and_excludes_upper_edges() {
    let world = ScriptWorld::default();
    world.add_player(1);
    for (id, kind, position) in [
        (1, 11, [1.0, 2.0, 0.0]),
        (2, 5, [1.0, 2.5, 0.0]),
        (3, 5, [1.5, 2.0, 100.0]),
        (4, 5, [3.0, 2.5, 0.0]),
        (5, 5, [1.5, 4.0, 0.0]),
        (6, 5, [0.5, 3.0, 0.0]),
        (7, 5, [2.0, 3.0, 0.0]),
    ] {
        let data = EntityData {
            coordinates: Coordinates {
                has_position: true,
                position,
                parent: None,
                seat: None,
            },
            ..EntityData::default()
        };
        world.add_entity(id, 1, kind, 0, data).unwrap();
        let entity = world.entity_for_object(id).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
    }
    assert_eq!(
        world.set_entity_bucket(world.entity_for_object(7).unwrap().handle, 2),
        Some(0)
    );

    world.clear_area([1.0, 2.0, 3.0, 4.0]);
    world.clear_area([1.0, 2.0, 3.0, 4.0]);
    let mut removed = world.take_script_removals();
    removed.sort_unstable();
    assert_eq!(removed, [2, 3, 7]);
}

#[test]
fn object_id_dump_tracks_grants_client_clones_and_server_slots() {
    let world = ScriptWorld::default();
    world.add_player(1);
    world.add_player(2);
    let objects = world.object_ids();
    let mut ids = objects.lock().unwrap();
    ids.grant(1, 3, |_| false);
    ids.grant(2, 2, |_| false);
    drop(ids);

    let snapshot = || {
        let (global, clients) = world.object_id_counts();
        let pair = |counts: &ObjectIdCounts| (counts.used, counts.sent);
        (pair(&global), pair(&clients[&1]), pair(&clients[&2]))
    };
    assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));

    world.add_entity(1, 1, 5, 0, EntityData::default()).unwrap();
    assert_eq!(snapshot(), ((1, 5), (1, 3), (0, 2)));
    world.remove_entity(1);
    assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));

    let handle = world
        .spawn(1, SpawnKind::Object { dynamic: true }, [0.0; 4], 0)
        .unwrap();
    let id = world.entity_for_handle(handle).unwrap().object_id;
    assert_eq!(snapshot(), ((1, 6), (0, 3), (0, 2)));
    world.transfer_entity(id, 2);
    assert_eq!(snapshot(), ((1, 6), (0, 3), (1, 3)));
    world.remove_entity(id);
    assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));
}

#[test]
fn control_request_policy_tracks_occupants_settlement_and_entity_lifetime() {
    let world = ScriptWorld::default();
    world.add_player(1);
    world.add_player(2);
    let player = EntityData {
        coordinates: Coordinates {
            seat: Some(VehicleSeat {
                vehicle: 3,
                index: 1,
            }),
            ..Coordinates::default()
        },
        ..EntityData::default()
    };
    for (id, kind, data) in [
        (3, 0, EntityData::default()),
        (4, 0, EntityData::default()),
        (5, 11, player),
    ] {
        world.add_entity(id, 1, kind, 0, data).unwrap();
        let entity = world.entity_for_object(id).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
    }
    let allows = |id, filter, settle| {
        world.allows_control_request(2, id, filter, settle, EntityLockdown::Inactive)
    };
    assert!(allows(3, RequestControlFilter::SettledPlayer, i32::MAX));
    assert!(!allows(3, RequestControlFilter::SettledPlayer, 0));
    assert!(!allows(3, RequestControlFilter::Player, 0));
    assert!(allows(4, RequestControlFilter::Player, 0));
    let allows_under_global_strict = || {
        world.allows_control_request(
            2,
            4,
            RequestControlFilter::Player,
            0,
            EntityLockdown::Strict,
        )
    };
    assert!(!allows_under_global_strict());
    world.set_lockdown(0, b"inactive");
    assert!(allows_under_global_strict());
    world.set_population(0, false);
    assert!(!allows(4, RequestControlFilter::Player, 0));
    let handle = world.entity_for_object(3).unwrap().handle;
    assert!(world.set_control_filter_override(handle, true));
    assert!(allows(3, RequestControlFilter::All, 0));
    world.set_population(0, true);
    assert!(!allows(4, RequestControlFilter::All, 0));
    assert!(!allows(5, RequestControlFilter::All, 0));
    world.remove_entity(3);
    assert!(!world.set_control_filter_override(handle, true));
    world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
    let replacement = world.entity_for_object(3).unwrap();
    assert!(world.resolve_creation(replacement.handle, true));
    assert!(!allows(3, RequestControlFilter::All, 0));
}

#[test]
fn rpc_creation_tokens_keep_owner_and_type_after_rejected_creates() {
    let world = ScriptWorld::default();
    for (player, altitude) in [(1, 200.0), (2, 20.0)] {
        world.add_player(player);
        world
            .add_entity(
                player,
                player,
                11,
                0,
                EntityData {
                    player_sync: PlayerSync {
                        position: [10.0, 10.0, altitude],
                        ..PlayerSync::default()
                    },
                    ..EntityData::default()
                },
            )
            .unwrap();
    }
    assert_eq!(world.reserve_vehicle([10.0, 10.0, 25.0]).unwrap().2, 2);
    assert_eq!(world.reserve_vehicle([10.0, 10.0, 195.0]).unwrap().2, 1);
    let (token, handle, target) = world.reserve_object([10.0, 10.0, 25.0]).unwrap();
    assert_eq!(target, Some(2));
    assert!(world.entity_for_handle(handle).is_none());
    world.set_lockdown(0, b"strict");
    assert!(
        world
            .add_entity(3, 1, 5, token, EntityData::default())
            .is_err()
    );
    assert!(
        world
            .add_entity(3, 2, 6, token, EntityData::default())
            .is_err()
    );
    world
        .add_entity(3, 2, 5, token, EntityData::default())
        .unwrap();
    assert_eq!(world.entity_for_handle(handle).unwrap().object_id, 3);

    let (token, handle, target) = world.reserve_ped_rpc().unwrap();
    assert_eq!(target, Some(1));
    world.remove_player(1);
    assert!(world.rpc_entity_argument(handle).is_none());
    assert!(
        world
            .add_entity(4, 2, 6, token, EntityData::default())
            .is_err()
    );
}

#[test]
fn remote_scene_permissions_follow_owner_and_reset_on_entity_replacement() {
    let world = ScriptWorld::default();
    world.add_player(1);
    world.add_player(2);
    world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
    world.add_entity(4, 1, 6, 0, EntityData::default()).unwrap();
    assert!(world.allows_scene_entities(1, [3, 4].into_iter()));
    assert!(world.allows_scene_entities(2, [9].into_iter()));
    assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
    let automobile = world.entity_for_object(3).unwrap();
    let ped = world.entity_for_object(4).unwrap();
    assert!(world.set_remote_scene_permission(automobile.handle, 1));
    assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
    assert!(world.set_remote_scene_permission(ped.handle, 2));
    assert!(world.allows_scene_entities(2, [3, 4].into_iter()));
    world.remove_entity(4);
    assert!(!world.set_remote_scene_permission(ped.handle, 1));
    assert!(world.allows_scene_entities(2, [3, 4].into_iter()));
    world.add_entity(4, 1, 6, 0, EntityData::default()).unwrap();
    assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
}

#[test]
fn deletion_flag_survives_detachment_until_its_own_removal_callback() {
    let world = ScriptWorld::default();
    world.add_player(1);
    world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
    let handle = world.entity_for_object(3).unwrap().handle;
    assert!(world.resolve_creation(handle, true));
    world.events();
    let marked = || world.entity_marked_as_no_longer_needed(handle);
    world.request_entity_deletion(handle);
    assert_eq!(marked(), Some(false));
    assert_eq!(world.take_script_removals(), [3]);
    assert_eq!(marked(), Some(true));
    world.remove_entity(3);
    assert!(world.rpc_target(handle).is_none());
    assert!(world.script_entity(handle).is_none());
    assert_eq!(marked(), Some(true));
    let WorldEvent::Removed(snapshot) = world.events().remove(0) else {
        panic!("missing removal");
    };
    world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
    let new = world.entity_for_object(3).unwrap().handle;
    assert_eq!(world.entity_marked_as_no_longer_needed(new), Some(false));
    assert_eq!(marked(), Some(true));
    world.with_removed_entity(snapshot, |_| assert_eq!(marked(), Some(true)));
    assert_eq!(marked(), None);
}

#[test]
fn removal_callback_reads_only_the_old_generation_of_a_reused_network_id() {
    let world = ScriptWorld::default();
    world.add_player(1);
    let create = || {
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        let entity = world.entity_for_object(3).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        entity.handle
    };
    let old = create();
    world.events();
    let bag = b"entity:3";
    assert!(world.set_state_bag(bag, b"old", b"before", true));
    world.remove_entity(3);
    let new = create();
    assert_ne!(old, new);
    assert!(world.set_state_bag(bag, b"new", b"after", true));
    let WorldEvent::Removed(snapshot) = world.events().remove(0) else {
        panic!("expected removal first");
    };
    assert!(world.script_entity(old).is_none());
    world.with_removed_entity(snapshot, |handle| {
        assert_eq!(handle, old);
        assert!(world.entity_for_handle(old).is_none());
        assert!(world.rpc_target(old).is_none());
        assert_eq!(world.entity_for_object(3).unwrap().handle, new);
        assert_eq!(world.script_entity(old).unwrap().object_id, 3);
        assert_eq!(world.entity_from_state_bag_name(bag).unwrap().handle, old);
        assert_eq!(world.state_bag_keys(bag), [b"old".to_vec()]);
        assert_eq!(world.state_bag_value(bag, b"old").unwrap(), b"before");
        assert!(world.state_bag_value(bag, b"new").is_none());
        assert!(!world.set_state_bag(bag, b"new", b"overwrite", true));
    });
    assert!(world.script_entity(old).is_none());
    assert_eq!(world.entity_from_state_bag_name(bag).unwrap().handle, new);
    assert_eq!(world.state_bag_keys(bag), [b"new".to_vec()]);
    assert_eq!(world.state_bag_value(bag, b"new").unwrap(), b"after");
}

#[test]
fn client_state_bag_writes_follow_current_ownership_and_entity_lifetime() {
    let world = ScriptWorld::default();
    world.add_player(1);
    world.add_player(2);
    world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
    let entity = world.entity_for_object(3).unwrap();
    assert!(world.resolve_creation(entity.handle, true));
    world.events();

    let queue = |player, name| {
        world.queue_client_state_bag_write(
            player,
            129 - player,
            StateBagPacket {
                name,
                key: b"test",
                value: b"\xc3",
            },
        );
    };
    queue(2, b"entity:3");
    queue(1, b"global");
    queue(1, b"player:2");
    queue(1, b"entity:03");
    assert!(world.events().is_empty());

    queue(1, b"entity:3");
    world.transfer_entity(3, 2);
    queue(1, b"entity:3");
    queue(2, b"entity:3");
    let events = world.events();
    let [
        WorldEvent::StateBagWrite(stale),
        WorldEvent::StateBagWrite(current),
    ] = events.as_slice()
    else {
        panic!("expected the previous and current owner writes");
    };
    assert!(!world.can_apply_client_state_bag_write(stale));
    assert!(!world.apply_client_state_bag_write(stale));
    assert!(world.apply_client_state_bag_write(current));
    assert_eq!(
        world.state_bag_value(b"entity:3", b"test"),
        Some(vec![0xc3])
    );
    world.remove_entity(3);
    world.add_entity(3, 2, 0, 0, EntityData::default()).unwrap();
    assert!(!world.apply_client_state_bag_write(current));
    assert_eq!(world.state_bag_value(b"entity:3", b"test"), None);
    world.events();

    queue(2, b"player:2");
    let events = world.events();
    let [WorldEvent::StateBagWrite(previous_session)] = events.as_slice() else {
        panic!("expected one player bag write");
    };
    world.remove_player(2);
    world.add_player(2);
    assert!(!world.apply_client_state_bag_write(previous_session));
    assert_eq!(world.state_bag_value(b"player:2", b"test"), None);
}

#[test]
fn departing_ped_keeps_vehicle_position_across_removal_and_object_reuse() {
    let world = ScriptWorld::default();
    world.add_player(1);
    assert!(world.snapshot_player_ped(1).is_none());
    let vehicle = [700.0, -16.0, 1.5];
    let create = |id, kind, position, seat| {
        let data = EntityData {
            coordinates: Coordinates {
                has_position: true,
                position,
                parent: None,
                seat,
            },
            ..Default::default()
        };
        world.add_entity(id, 1, kind, 0, data).unwrap();
        let handle = world.entity_for_object(id).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
        handle
    };
    create(2, 0, vehicle, None);
    let handle = create(
        3,
        11,
        [12.0; 3],
        Some(VehicleSeat {
            vehicle: 2,
            index: 0,
        }),
    );
    assert_eq!(world.entity_coordinates(handle), Some(vehicle));
    let before = world.snapshot_player_ped(1).unwrap();
    world.remove_entity(3);
    world.notify_scope(2, 1, false);
    let removed = world.snapshot_player_ped(1).unwrap();
    let scope = world
        .events()
        .into_iter()
        .find_map(|event| match event {
            WorldEvent::Scope { departing, .. } => departing,
            _ => None,
        })
        .unwrap();
    world.remove_entity(2);
    world.remove_player(1);
    world.add_player(1);
    assert!(world.snapshot_player_ped(1).is_none());
    create(2, 0, [99.0; 3], None);
    let replacement = create(3, 11, [46.0; 3], None);
    for snapshot in [before, removed, scope] {
        world.with_departing_player(snapshot, || {
            assert_eq!(world.player_ped(1), Some(handle));
            assert!(world.entity_exists(handle));
            assert_eq!(world.entity_coordinates(handle), Some(vehicle));
            assert!(world.rpc_target(handle).is_none());
            assert_eq!(world.entity_for_object(3).unwrap().handle, replacement);
        });
        assert!(!world.entity_exists(handle));
        assert_eq!(world.player_ped(1), Some(replacement));
        assert_eq!(world.entity_coordinates(replacement), Some([46.0; 3]));
    }
}
