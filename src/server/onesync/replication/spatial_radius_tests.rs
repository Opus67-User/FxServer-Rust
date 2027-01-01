use super::super::{BitOutput, ClientClone, ClientPacket, NodeData, PLAYER_TYPE};
use super::*;
use std::collections::BTreeSet;

fn grid() -> (Replication, ScriptWorld) {
    let world = ScriptWorld::default();
    let mut sync = Replication {
        big: true,
        ..Default::default()
    };
    sync.set_script_world(world.clone());
    for id in 1..=256 {
        sync.add_peer(id);
        let mut bits = BitOutput::default();
        bits.write(13, 5);
        bits.write(5, 0b11001);
        bits.write(12, 0);
        let create = ClientClone::Create {
            object_id: id,
            uniqifier: 14,
            entity_type: PLAYER_TYPE,
            creation_token: 7,
            payload: bits.bytes,
        };
        sync.handle(id, ClientPacket::Clones(vec![create]), |_| true)
            .unwrap();
        assert!(world.resolve_creation(world.entity_for_object(id).unwrap().handle, true));
        assert!(world.set_player_culling_radius(id, 100.0));
        let tree = &mut sync.entities.get_mut(&id).unwrap().tree;
        let mut sector = BitOutput::default();
        let n = usize::from(id - 1);
        sector.write(10, 448 + n % 32 * 4);
        sector.write(10, 496 + n / 32 * 4);
        sector.write(6, 25);
        tree.nodes[28] = Some(NodeData {
            bits: sector.bytes,
            len: sector.offset,
        });
        tree.nodes[29] = Some(NodeData {
            bits: vec![0; 5],
            len: 37,
        });
    }
    (sync, world)
}

fn visibility(
    sync: &Replication,
    scope: &StreamScope<'_>,
    index: &SpatialIndex,
    recipient: &Recipient,
    indexed: bool,
) -> Vec<u16> {
    let player = &sync.players[&recipient.id];
    let selected = indexed.then(|| index.select(scope, recipient, player).unwrap());
    let visible = |id, entity: &Entity| {
        scope
            .relevant(
                recipient,
                id,
                entity,
                index.position(id),
                scope.world.and_then(|world| world.entity(id)),
                player.visible.contains_key(&id),
            )
            .is_some()
    };
    let ids: Vec<u16> = sync.entities.keys().copied().collect();
    match selected {
        Some(slots) => slots
            .into_iter()
            .map(|slot| ids[usize::from(slot)])
            .filter(|id| visible(*id, &sync.entities[id]))
            .collect(),
        None => sync
            .entities
            .iter()
            .filter_map(|(&id, entity)| visible(id, entity).then_some(id))
            .collect(),
    }
}

fn compare(rounds: usize, indexed: bool) {
    let (sync, world) = grid();
    let index = sync.spatial_index().unwrap();
    let state = world.read();
    let scope = StreamScope {
        entities: &sync.entities,
        big: true,
        settings: sync.settings,
        collision: sync
            .collision
            .as_ref()
            .map(super::super::collision::CollisionMap::view),
        world: Some(&state),
        population: None,
        occupied: &BTreeSet::new(),
        index: Some(&index),
        now_millis: 0,
    };
    let mut cases = Vec::new();
    for id in 1..=256 {
        let [x, y, z] = sync.recipient(id, Some(&state), 0).focus.unwrap();
        let edge = (x + 8192.).div_euclid(450.) * 450. - 8192.;
        let neighbor = if id == 256 { 255 } else { id + 1 };
        let [nx, ny, _] = index.position(neighbor).unwrap();
        for (focus, y) in [
            (x, y),
            (nx + 99., ny),
            (nx + 100., ny),
            (nx + 101., ny),
            (edge - 1., y),
            (edge + 1., y),
        ] {
            let mut recipient = sync.recipient(id, Some(&state), 0);
            recipient.focus = Some([focus, y, z]);
            let expected = visibility(&sync, &scope, &index, &recipient, false);
            assert_eq!(
                visibility(&sync, &scope, &index, &recipient, true),
                expected,
                "{id} at {focus}"
            );
            cases.push((recipient, expected));
        }
    }
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        for (recipient, expected) in &cases {
            assert_eq!(
                &visibility(&sync, &scope, &index, recipient, indexed),
                expected
            );
        }
    }
    eprintln!(
        "indexed={indexed} cases={} elapsed={:?}",
        rounds * cases.len(),
        start.elapsed()
    );
}

#[test]
fn small_radius_visibility() {
    compare(0, true);
}
