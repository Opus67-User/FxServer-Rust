use super::*;

fn pending(index: i32) -> PendingCreation {
    PendingCreation {
        kind: CreationKind::Object,
        handle: FIRST_HANDLE + index,
        owner: Some(1),
        expires: Instant::now() + CREATION_TIMEOUT,
    }
}

#[test]
fn reservations_follow_creation_expiry_release_and_disconnect() {
    let scripts = ScriptWorld::default();
    scripts.add_player(1);
    {
        let mut world = scripts.read();
        for index in 0..4 {
            world
                .pending_creations
                .insert(index as u32 + 1, pending(index));
        }
        let mut expired = pending(4);
        expired.expires = Instant::now();
        world.pending_creations.insert(5, expired);
        world.next_handle += 5;
    }
    assert_eq!(scripts.rpc_entity_argument(FIRST_HANDLE), Some(0x8000_0001));
    assert_eq!(scripts.rpc_entity_argument(FIRST_HANDLE + 4), None);
    assert!(
        scripts
            .add_entity(7, 1, 5, 1, EntityData::default())
            .is_ok()
    );
    scripts.release_creation(2);
    let (_, unowned, _) = scripts.reserve_ped_rpc().unwrap();
    {
        let world = scripts.read();
        for index in [0, 1, 4] {
            assert!(world.rpc_pending_creation(FIRST_HANDLE + index).is_none());
        }
        assert_eq!(world.pending_creations.len(), 3);
        assert_eq!(world.pending_creations.by_handle.len(), 3);
    }
    scripts.remove_player(1);
    let world = scripts.read();
    assert_eq!(world.pending_creations.len(), 1);
    assert_eq!(world.pending_creations.by_handle.len(), 1);
    assert!(world.rpc_pending_creation(unowned).is_some());
    assert!(world.rpc_pending_creation(FIRST_HANDLE + 2).is_none());
}
