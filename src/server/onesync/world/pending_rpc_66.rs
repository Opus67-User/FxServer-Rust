use super::*;
use std::hint::black_box;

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

#[test]
#[ignore = "release microbenchmark"]
fn indexed_lookup_128() {
    measure(World::rpc_pending_creation);
}

#[test]
#[ignore = "release microbenchmark"]
fn linear_lookup_128() {
    measure(|world, handle| {
        world
            .pending_creations
            .by_token
            .iter()
            .find_map(|(&token, pending)| {
                (pending.handle == handle && pending.expires > Instant::now())
                    .then_some((token, pending))
            })
    });
}

fn measure(lookup: impl Fn(&World, i32) -> Option<(u32, &PendingCreation)>) {
    let mut world = World::default();
    for index in 0..128 {
        world
            .pending_creations
            .insert(((index * 73) % 128 + 1) as u32, pending(index));
    }
    for offset in [0, 128] {
        let start = Instant::now();
        let mut sum = 0u64;
        for i in 0..1_280_000 {
            let handle = FIRST_HANDLE + offset + i % 128;
            if let Some((token, entry)) = black_box(lookup(&world, black_box(handle))) {
                sum += u64::from(token);
                assert_eq!(entry.handle, handle);
            }
        }
        assert_eq!(sum, if offset == 0 { 82_560_000 } else { 0 });
        println!(
            "offset={offset} ns/op={} sum={sum}",
            start.elapsed().as_nanos() / 1_280_000
        );
    }
}
