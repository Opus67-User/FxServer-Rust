use super::super::{
    BitOutput, ClientClone, MAX_OWNED_ENTITIES, PLAYER_TYPE, Replication, STALE_OWNER_MILLIS,
    ScriptWorld,
};
use std::time::Instant;

fn create(object_id: u16, entity_type: u8) -> ClientClone {
    let mut bits = BitOutput::default();
    let fields = if entity_type == PLAYER_TYPE { 1 } else { 2 };
    for _ in 0..fields {
        bits.write(13, 5);
        bits.write(5, 0b11001);
    }
    bits.write(24, 0);
    ClientClone::Create {
        object_id,
        entity_type,
        uniqifier: 14,
        creation_token: 0,
        payload: bits.bytes,
    }
}

fn leaving_bucket(vehicles: usize) -> (Replication, ScriptWorld) {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    let mut next = 4;
    for (peer, count) in [(1, vehicles), (2, MAX_OWNED_ENTITIES - 2), (3, 0)] {
        sync.add_peer(peer);
        let mut records = vec![create(peer, PLAYER_TYPE)];
        for _ in 0..count {
            records.push(create(next, 0));
            next += 1;
        }
        sync.handle_clones(peer, records, |_| true, 0).unwrap();
        assert_eq!(sync.players[&peer].owned.len(), count + 1);
        for &id in &sync.players[&peer].owned {
            let entity = world.entity_for_object(id).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
        }
    }
    assert_eq!(world.set_player_bucket(1, 1), Some(0));
    (sync, world)
}

#[test]
fn simultaneous_migrations_use_the_next_peer_in_the_same_tick() {
    for now in [1, STALE_OWNER_MILLIS + 1] {
        let (mut sync, world) = leaving_bucket(2);
        let transfers = sync.process_world_with_population(now, None);
        assert_eq!(transfers, [(4, 1, 2), (5, 1, 3)]);
        for (id, _, target) in transfers {
            assert_eq!(sync.entities[&id].owner, target);
            assert_eq!(world.entity_for_object(id).unwrap().owner, target);
            assert!(sync.players[&target].owned.contains(&id));
        }
        assert_eq!(sync.players[&1].owned.len(), 1);
        assert_eq!(sync.players[&2].owned.len(), MAX_OWNED_ENTITIES);
        assert_eq!(sync.players[&3].owned.len(), 2);
    }
}

#[test]
#[ignore = "release performance probe"]
fn mass_migration_tick() {
    let count = MAX_OWNED_ENTITIES - 1;
    let mut samples = Vec::new();
    let mut total = 0;
    for step in 0..104 {
        let (mut sync, _) = leaving_bucket(count);
        let start = Instant::now();
        let transfers = sync.process_world_with_population(1, None);
        if step >= 3 {
            samples.push(start.elapsed().as_nanos() as u64);
            total += transfers.len() as u64;
        }
        assert!(
            sync.players
                .values()
                .all(|player| player.owned.len() <= MAX_OWNED_ENTITIES)
        );
    }
    crate::performance::report("mass_migration_tick", samples, total);
    assert_eq!(total, 101 * count as u64);
}

#[test]
fn previous_owner_cannot_roll_back_a_vehicle_after_the_new_owner_updates_it() {
    fn position(sector: usize, timestamp: u32) -> Vec<ClientClone> {
        let mut bits = BitOutput::default();
        bits.write(4, 0b1011);
        bits.write(13, 26);
        bits.write(10, sector);
        bits.write(10, 512);
        bits.write(6, 25);
        bits.write(1, 1);
        bits.write(13, 36);
        bits.write(24, 0);
        bits.write(12, 4095);
        bits.write(16, 0);
        vec![
            ClientClone::Timestamp(timestamp),
            ClientClone::Sync {
                object_id: 3,
                uniqifier: 14,
                payload: bits.bytes,
            },
        ]
    }

    let mut sync = Replication::default();
    for peer in [1, 2] {
        sync.add_peer(peer);
        let mut records = vec![create(peer, PLAYER_TYPE)];
        if peer == 1 {
            records.push(create(3, 0));
            records.extend(position(512, 40));
        }
        sync.handle_clones(peer, records, |_| true, 0).unwrap();
    }
    sync.frame(2, 1).unwrap();
    assert_eq!(sync.transfer_entity(1, 2, 3), [(3, 2)]);
    let entity = &sync.entities[&3];
    let start = entity.previous_owner.as_ref().unwrap().migrated_at;
    let initial = entity.position_3d().unwrap();
    sync.handle_clones(2, position(513, 60), |_| true, start + 10)
        .unwrap();
    let entity = &sync.entities[&3];
    let current = entity.position_3d().unwrap();
    let revision = entity.revision;
    assert!(!entity.awaiting_owner);
    assert_ne!(initial, current);
    assert!(sync.can_request_control(1, 2, 3));
    sync.handle_clones(1, position(512, 50), |_| false, start + 500)
        .unwrap();
    let entity = &sync.entities[&3];
    assert_eq!(entity.owner, 2);
    assert_eq!(entity.position_3d(), Some(current));
    assert_eq!(entity.revision, revision);
    assert_eq!(entity.timestamp, 60);
    assert_eq!(entity.last_received, start + 10);
    assert!(!entity.needs_owner_update());
}
