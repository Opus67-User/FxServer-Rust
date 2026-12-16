use super::super::EntityData;
use super::*;

fn populate(world: &ScriptWorld, id: u16) {
    world
        .add_entity(
            id,
            id,
            11,
            0,
            EntityData {
                player_sync: PlayerSync {
                    position: [f32::from(id), 0.0, 0.0],
                    ..PlayerSync::default()
                },
                ..EntityData::default()
            },
        )
        .unwrap();
}

#[test]
#[ignore]
fn reserve_near_measurement() {
    let world = ScriptWorld::default();
    for id in 1..=256 {
        world.add_player(id);
        populate(&world, id);
    }
    let start = Instant::now();
    let mut checksum = 0u64;
    for i in 0..256000 {
        let x = (i % 256 + 1) as f32;
        let (token, _, owner) = world.reserve_vehicle([x, 0.0, 0.0]).unwrap();
        world.release_creation(token);
        checksum += u64::from(owner);
    }
    println!("{:?} {checksum}", start.elapsed());
    assert_eq!(checksum, 32896000);
}

#[test]
fn reserve_near_evaluates_each_player_once() {
    let mut calls = [0; 256];
    let selected = nearest_player(1..=256, |id| {
        calls[usize::from(id - 1)] += 1;
        f32::from(id.abs_diff(128))
    });
    assert_eq!(calls, [1; 256]);
    assert_eq!(selected, Some(128));
}

fn previous_owner(world: &ScriptWorld) -> Option<u16> {
    let world = world.read();
    let mut calls = 0;
    let mut distance = |id| {
        calls += 1;
        world
            .player_focus_position(id)
            .map_or(f32::INFINITY, |[x, y, z]| {
                (128.0 - x).powi(2) + y.powi(2) + z.powi(2)
            })
    };
    let owner = world
        .players
        .keys()
        .copied()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
    assert_eq!(calls, 510);
    owner
}

#[test]
fn reserve_near_preserves_owner_for_ties_and_missing_positions() {
    let world = ScriptWorld::default();
    let position = [128.0, 0.0, 0.0];
    assert!(world.reserve_vehicle(position).is_none());
    for id in (1..=256).rev() {
        world.add_player(id);
    }
    for (new_ped, expected) in [(None, 1), (Some(129), 129), (Some(127), 127)] {
        if let Some(id) = new_ped {
            populate(&world, id);
        }
        let previous = previous_owner(&world);
        assert_eq!(previous, Some(expected));
        assert_eq!(world.reserve_object(position).unwrap().2, previous);
        assert_eq!(world.reserve_vehicle(position).unwrap().2, expected);
    }
}
