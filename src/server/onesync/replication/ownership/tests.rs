use super::super::{
    BTreeSet, BitOutput, ClientClone, MAX_OWNED_ENTITIES, NodeData, PLAYER_TYPE, Population,
    Replication, STALE_OWNER_MILLIS, ScriptWorld, SpawnKind, StreamScope,
};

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
fn distant_vehicles_still_reach_peers_with_a_wider_radius_or_the_sector() {
    fn spawn(world: &ScriptWorld, x: f32) -> u16 {
        let handle = world
            .spawn(0xeb70965f, SpawnKind::Automobile, [x, 10.0, 30.0, 0.0], 0)
            .unwrap();
        (1..=u16::MAX)
            .find(|&id| {
                world
                    .entity_for_object(id)
                    .is_some_and(|entity| entity.handle == handle)
            })
            .unwrap()
    }
    let world = ScriptWorld::default();
    let mut sync = Replication {
        big: true,
        ..Replication::default()
    };
    sync.set_script_world(world.clone());
    for peer in [1, 2, 3] {
        sync.add_peer(peer);
        sync.handle_clones(peer, vec![create(peer, PLAYER_TYPE)], |_| true, 0)
            .unwrap();
        let entity = world.entity_for_object(peer).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        let tree = &mut sync.entities.get_mut(&peer).unwrap().tree;
        for (node, len) in [(28, 26), (29, 37)] {
            let mut bits = BitOutput::default();
            if node == 28 {
                bits.write(10, 512);
                bits.write(10, 512);
                bits.write(6, 25);
            } else {
                bits.write(37, 0);
            }
            tree.nodes[node] = Some(NodeData {
                bits: bits.bytes,
                len,
            });
        }
    }
    let mut population = Population::default();
    for now in [0, 200] {
        population.update(now, [(3, 0, [900.0, 10.0])].into_iter());
    }
    let near = spawn(&world, 100.0);
    let in_sector = spawn(&world, 900.0);
    let remote = spawn(&world, 3000.0);
    let owners = |sync: &Replication| [near, in_sector, remote].map(|id| sync.entities[&id].owner);
    sync.process_world_with_population(1, Some(&population));
    assert_eq!(owners(&sync), [1, 3, 0]);
    assert!(world.set_player_culling_radius(2, 4000.0));
    sync.process_world_with_population(2, Some(&population));
    assert_eq!(owners(&sync), [1, 3, 2]);
    assert!(world.set_player_culling_radius(2, 0.0));
    sync.process_world_with_population(3, Some(&population));
    assert_eq!(owners(&sync), [1, 3, 0]);
    let handle = world.entity_for_object(remote).unwrap().handle;
    world.set_entity_culling_radius(handle, 4000.0);
    sync.process_world_with_population(4, Some(&population));
    assert_eq!(owners(&sync), [1, 3, 1]);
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

#[test]
fn nearby_peers_hold_everyone_inside_the_streaming_distance() {
    let mut sync = Replication::new(false);
    sync.add_peer(1);
    let mut seed = 1_u32;
    let mut place = |range: f32| {
        [(); 3].map(|()| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 * range - range
        })
    };
    let peers: Vec<_> = (1..=300)
        .map(|id| {
            let mut peer = sync.recipient(1, None, 0);
            peer.id = id;
            peer.focus = (id % 50 != 0).then(|| place(3000.0));
            peer.camera_position = match id % 7 {
                0 => None,
                1 => Some(place(3000.0)),
                2 => Some([f32::NAN; 3]),
                _ => peer.focus,
            };
            peer.custom_radius = id % 40 == 0;
            peer
        })
        .collect();
    let occupied = BTreeSet::new();
    let scope = StreamScope {
        entities: &sync.entities,
        big: true,
        settings: sync.settings,
        collision: None,
        world: None,
        population: None,
        occupied: &occupied,
        index: None,
        now_millis: 0,
    };
    let nearby = super::NearbyPeers::new(peers.iter());
    let mut skipped = 0;
    for _ in 0..500 {
        let position = place(3500.0);
        let around = nearby.around(position, None);
        assert!(around.is_sorted_by(|left, right| left < right));
        for peer in &peers {
            let found = around.binary_search(&peer.id).is_ok();
            assert!(found || scope.beyond_streaming(peer, position));
            skipped += usize::from(!found);
        }
    }
    assert!(skipped > 100_000, "{skipped}");
}
