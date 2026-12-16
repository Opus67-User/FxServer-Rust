use super::*;

fn linked_train() -> (Replication, ScriptWorld) {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![
            create(24),
            land_entity(25, TRAIN_TYPE, 2),
            land_entity(26, TRAIN_TYPE, 2),
        ]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    for event in world.events() {
        let crate::server::WorldEvent::Creating(handle) = event else {
            panic!("unexpected initial world event");
        };
        assert!(world.resolve_creation(handle, true));
    }
    for (id, train) in [
        (
            25,
            TrainState {
                engine: 25,
                backward: 26,
                is_engine: true,
                ..TrainState::default()
            },
        ),
        (
            26,
            TrainState {
                engine: 25,
                forward: 25,
                ..TrainState::default()
            },
        ),
    ] {
        world.update_entity(
            id,
            EntityData {
                train: Some(train),
                ..EntityData::default()
            },
        );
    }

    (sync, world)
}

#[test]
fn linked_train_transfers_together_on_carriage_takeover_and_disconnect() {
    for disconnect in [true, false] {
        let (mut sync, world) = linked_train();
        sync.frame(20, 42).unwrap();
        let moved = if disconnect {
            sync.remove_peer(10)
        } else {
            sync.handle(
                10,
                ClientPacket::Clones(vec![ClientClone::Takeover {
                    object_id: 26,
                    client_id: 20,
                }]),
                |id| matches!(id, 25 | 26),
            )
            .unwrap()
            .transfers
        };
        assert_eq!(moved, [(25, 20), (26, 20)]);
        for id in [25, 26] {
            assert_eq!(world.entity_for_object(id).unwrap().owner, 20);
            assert!(sync.players[&20].owned.contains(&id));
        }
    }
}

#[test]
fn linked_train_rejects_partial_visibility_capacity_and_cycles_before_moving_any_car() {
    let (mut sync, world) = linked_train();
    sync.frame(20, 42).unwrap();
    let other = sync.players.get_mut(&20).unwrap();
    let carriage = other.visible.remove(&26).unwrap();
    assert!(sync.transfer_entity(10, 20, 25).is_empty());
    let other = sync.players.get_mut(&20).unwrap();
    other.visible.insert(26, carriage);
    other
        .owned
        .extend(1000..1000 + MAX_OWNED_ENTITIES as u16 - 2);
    assert!(sync.transfer_entity(10, 20, 26).is_empty());
    sync.players
        .get_mut(&20)
        .unwrap()
        .owned
        .retain(|&id| id < 1000);
    world.update_entity(
        26,
        EntityData {
            train: Some(TrainState {
                engine: 25,
                forward: 25,
                backward: 25,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    assert!(sync.transfer_entity(10, 20, 26).is_empty());
    for id in [25, 26] {
        assert_eq!(world.entity_for_object(id).unwrap().owner, 10);
        assert!(sync.players[&10].owned.contains(&id));
    }
}

#[test]
fn bucket_migration_waits_for_a_live_player_clone_before_moving_the_train() {
    let (mut sync, world) = linked_train();
    sync.frame(20, 42).unwrap();
    sync.handle(
        20,
        ClientPacket::Clones(vec![ClientClone::Remove {
            object_id: 27,
            uniqifier: 14,
        }]),
        |_| true,
    )
    .unwrap();
    assert_eq!(world.set_player_bucket(10, 5), Some(0));
    assert!(sync.process_world_with_population(100, None).is_empty());
    near_player(&mut sync, &world, 20, 28);
    assert_eq!(
        sync.process_world_with_population(120, None),
        [(25, 10, 20), (26, 10, 20)]
    );
}

#[test]
fn reassigns_linked_train_after_its_owner_leaves_the_bucket() {
    let (mut sync, world) = linked_train();
    assert!(sync.process_world_with_population(100, None).is_empty());
    assert_eq!(world.set_player_bucket(10, 5), Some(0));
    assert!(sync.process_world_with_population(100, None).is_empty());
    sync.frame(20, 42).unwrap();
    assert_eq!(
        sync.process_world_with_population(100, None),
        [(25, 10, 20), (26, 10, 20)]
    );
    for id in [25, 26] {
        assert_eq!(world.entity_for_object(id).unwrap().owner, 20);
        assert!(!sync.players[&10].owned.contains(&id));
        assert!(sync.players[&20].owned.contains(&id));
    }
    assert!(sync.process_world_with_population(100, None).is_empty());
}
