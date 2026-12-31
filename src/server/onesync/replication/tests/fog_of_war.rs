use super::*;
use std::fs;

mod decoy;
mod forged;
mod profile;
mod shots;

fn wall(x: f32, top: f32, material: u8, flags: u16) -> Vec<u8> {
    panel(x, 2.0, top, material, flags)
}

fn panel(x: f32, half_width: f32, top: f32, material: u8, flags: u16) -> Vec<u8> {
    let a = [x, -half_width, 90.0];
    let b = [x, half_width, 90.0];
    let c = [x, half_width, top];
    let d = [x, -half_width, top];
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
fn the_padding_setting_decides_how_far_behind_a_corner_a_player_is_shown() {
    let root = profile(&wall(27.0, 97.0, 1, 0));
    let mut sync = Replication {
        collision: Some(collision::CollisionMap::load(root.path()).unwrap()),
        ..Replication::default()
    };
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let eye = [0.0, 0.0, 94.65];
    for (value, one_meter, two_and_a_half) in [
        ("1.2", true, false),
        ("0.5", false, false),
        ("0", false, false),
        ("3", true, true),
        ("-4", false, false),
        ("100", true, true),
        ("nan", true, false),
        ("wide", true, false),
    ] {
        StartupState::write(&state).set_convar(b"sv_fogOfWarPadding", value.as_bytes());
        sync.update_settings(ReplicationSettings {
            fog_of_war: true,
            ..ReplicationSettings::from_state(&StartupState::read(&state))
        });
        let map = sync.collision.as_ref().unwrap();
        let shown = |y| map.player_visible(eye, eye, [28.0, y, 94.0], false);
        assert_eq!(
            (shown(1.0), shown(-0.5)),
            (one_meter, two_and_a_half),
            "{value}"
        );
    }
}

#[test]
fn several_threads_hide_the_same_players_as_one() {
    const PLAYERS: u16 = 96;
    let records: Vec<u8> = (0..40)
        .flat_map(|i| panel(20. + i as f32 * 7., 6. + (i % 5) as f32 * 9., 97., 1, 0))
        .collect();
    let root = profile(&records);
    let order: Vec<u16> = (1..=PLAYERS).collect();
    let mut servers = [1, 4].map(|threads| {
        let (mut sync, world) = big_world(PLAYERS);
        sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
        sync.settings.fog_of_war = true;
        (sync, world, threads)
    });
    let (mut shown, mut hidden) = (0, 0);
    for step in 1..=60_u64 {
        let frames = servers.each_mut().map(|(sync, _, threads)| {
            let now = 1_000_000 + step * 20;
            for id in (1..=PLAYERS).filter(|&id| (step + u64::from(id)).is_multiple_of(3)) {
                let (lane, row) = (f32::from(id % 12), f32::from(id / 12));
                let walked = step as f32 * 0.14 * if id % 2 == 0 { 1. } else { -1. };
                let position = [22. + lane * 23. + walked, row * 7. - 24. + walked, 94.];
                sync.handle_clones(id, vec![position_at(id, position)], |_| true, now);
            }
            if step == 40 {
                sync.collision.as_mut().unwrap().clear_cache();
            }
            sync.follow_players(now);
            sync.frame_work = std::time::Duration::from_secs(1);
            let index = sync.spatial_index();
            let occupied = sync.occupied_vehicles();
            sync.frames_for_tick(&order, now, None, &occupied, index.as_ref(), *threads, None)
        });
        assert_eq!(frames[0], frames[1], "step {step}");
        for id in &order {
            let [alone, together] = servers
                .each_ref()
                .map(|(sync, _, _)| sync.players[id].visible.keys().copied().collect::<Vec<_>>());
            assert_eq!(alone, together, "step {step}, player {id}");
            shown += alone.len();
            hidden += usize::from(PLAYERS) - alone.len();
        }
    }
    assert!(shown > 10_000 && hidden > 10_000, "{shown} {hidden}");
}

#[test]
fn enabling_without_a_loaded_map_cannot_hide_everyone() {
    let root = tempfile::tempdir().unwrap();
    let mut sync = OneSync::for_test(2);
    {
        let mut state = StartupState::write(&sync.state);
        state.server_root = root.path().to_owned();
        state.set_convar(b"sv_enableFogOfWar", b"true");
        assert!(sync.replication.initialize_settings(&mut state).is_err());
        assert_eq!(state.text_convar("sv_enableFogOfWar"), "false");
        assert!(!sync.replication.settings.fog_of_war);
        state.set_convar(b"sv_enableFogOfWar", b"true");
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
    sync_update(id, &tree)
}

fn position_at(id: u16, position: [f32; 3]) -> ClientClone {
    let mut tree = SyncTree::empty(&PLAYER_TREE);
    place(&mut tree, 28, 29, true, position);
    sync_update(id, &tree)
}

fn car_at(id: u16, position: [f32; 3]) -> ClientClone {
    let mut tree = SyncTree::empty(&AUTOMOBILE_TREE);
    place(&mut tree, 16, 17, false, position);
    sync_update(id, &tree)
}

fn place(tree: &mut SyncTree, sector: usize, offset: usize, player: bool, [x, y, z]: [f32; 3]) {
    let split = |value: f32, size: f32| {
        let cell = (value / size).floor();
        let offset = ((value / size - cell) * 4095.).round();
        (cell as usize, offset as usize)
    };
    let (east, x) = split(x + 512. * 54., 54.);
    let (north, y) = split(y + 512. * 54., 54.);
    let (level, z) = split(z + 1700., 69.);
    let mut cells = BitOutput::default();
    cells.write(10, east);
    cells.write(10, north);
    cells.write(6, level);
    let mut offsets = BitOutput::default();
    offsets.write(usize::from(player), 0);
    for value in [x, y, z] {
        offsets.write(12, value);
    }
    for (index, data) in [(sector, cells), (offset, offsets)] {
        tree.nodes[index] = Some(NodeData {
            bits: data.bytes,
            len: data.offset,
        });
    }
}

fn sync_update(id: u16, tree: &SyncTree) -> ClientClone {
    let mut bits = BitOutput::default();
    bits.write(1, 1);
    emit_client_update(tree.schema, &mut bits, &tree.nodes, true);
    ClientClone::Sync {
        object_id: id,
        uniqifier: 14,
        payload: bits.bytes,
    }
}

fn camera_payload(vehicle: i32, [x, y, z]: [f32; 3]) -> Vec<u8> {
    rmp_serde::to_vec(&(vehicle, x, y, z)).unwrap()
}

fn camera_pair(root: &tempfile::TempDir) -> OneSync {
    let mut sync = wire_pair(None);
    sync.enable_fog_for_test(root.path()).unwrap();
    sync.route(1, &clone_wire(&[create(1), position(1, 513)]))
        .unwrap();
    sync.route(2, &clone_wire(&[create(65), position(65, 512)]))
        .unwrap();
    sync
}

fn fog_origin(sync: &OneSync, player: u16) -> Option<[f32; 3]> {
    sync.replication
        .recipient(player, None, 0)
        .fog_origin(sync.replication.collision.as_ref()?.view())
}

fn receives_car(sync: &mut Replication, player: u16, car: u16) {
    sync.players.get_mut(&player).unwrap().visible.insert(
        car,
        Visibility {
            uniqifier: 14,
            create_frame: Some(0),
            ..Visibility::default()
        },
    );
}

fn sit(sync: &mut Replication, ped: u16, vehicle: usize, seat: usize) {
    sync.entities.get_mut(&ped).unwrap().tree.nodes[4] = Some(seat_node(vehicle, seat));
}

fn seat_node(vehicle: usize, seat: usize) -> NodeData {
    let mut data = BitOutput::default();
    data.write(30, 1);
    data.write(13, vehicle);
    data.write(1, 1);
    data.write(5, seat);
    NodeData {
        bits: data.bytes,
        len: data.offset,
    }
}

#[test]
fn rising_camera_sees_across_a_ledge_only_in_its_own_direction() {
    for root in profiles(&wall(27., 95., 1, 0)) {
        let mut sync = camera_pair(&root);
        assert!(received(&mut sync, 1).is_empty());
        sync.report_camera(2, &camera_payload(-1, [0., 0., 1.]));
        assert!(received(&mut sync, 2).is_empty());
        sync.report_camera(2, &camera_payload(-1, [0., 0., 2.]));
        assert!(received(&mut sync, 3).contains(&WireRecord::Create(1, 14)));
        acknowledge(&mut sync, 1, &[1]);
        assert!(sync.game_event_in_scope(1, 2));
        let reverse: Vec<_> = sync
            .frame(1, 200)
            .unwrap()
            .iter()
            .flat_map(|p| outbound_records(p))
            .collect();
        assert!(!reverse.contains(&WireRecord::Create(65, 14)));
        sync.report_camera(2, &camera_payload(-1, [0., 0., 0.4]));
        assert!(!received(&mut sync, 4).contains(&WireRecord::Cull(1, 14)));
        assert!(sync.game_event_in_scope(1, 2));
        assert_eq!(received(&mut sync, 20), [WireRecord::Cull(1, 14)]);
        assert!(!sync.game_event_in_scope(1, 2));
    }
}

fn step(sync: &mut OneSync, now: u64, target: [f32; 3]) -> Vec<WireRecord> {
    sync.replication
        .handle_clones(1, vec![position_at(1, target)], |_| true, now);
    sync.frame(2, now)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect()
}

#[test]
fn a_running_player_appears_before_leaving_cover_and_does_not_blink_when_turning_back() {
    for root in profiles(&wall(27., 98., 1, 0)) {
        let mut sync = camera_pair(&root);
        let map = collision::CollisionMap::load(root.path()).unwrap();
        let mut now = control::clock_millis() + 1000;
        let mut y = 0.;
        while !step(&mut sync, now, [54., y, 94.]).contains(&WireRecord::Create(1, 14)) {
            now += 20;
            y += 0.14;
            assert!(!map.visible([0., 0., 94.], [54., y, 94.]), "late at {y}");
        }
        assert!((1. ..3.).contains(&y), "{y}");
        acknowledge(&mut sync, 1, &[1]);
        let turned = now;
        let culled = loop {
            now += 20;
            y = (y - 0.14).max(0.);
            if step(&mut sync, now, [54., y, 94.]).contains(&WireRecord::Cull(1, 14)) {
                break now - turned;
            }
            assert!(now - turned < 2000);
        };
        assert!(culled >= 500, "{culled}");
    }
}

#[test]
fn a_car_and_its_driver_appear_before_leaving_cover() {
    let root = profile(&panel(27., 10., 98., 1, 0));
    let mut sync = camera_pair(&root);
    let map = collision::CollisionMap::load(root.path()).unwrap();
    let mut driver = SyncTree::empty(&PLAYER_TREE);
    driver.nodes[4] = Some(seat_node(2, 0));
    sync.route(
        1,
        &clone_wire(&[
            land_entity(2, 0, 2),
            vehicle_position_update(Some(513)),
            sync_update(1, &driver),
        ]),
    )
    .unwrap();
    let mut created = BTreeSet::new();
    let mut y = 0.;
    let start = control::clock_millis() + 1000;
    for now in (start..).step_by(20) {
        y += 0.6;
        sync.replication
            .handle_clones(1, vec![car_at(2, [54., y, 94.])], |_| true, now);
        assert!(
            !map.target_visible([0., 0., 94.65], [54., y, 94.], None),
            "late at {y}"
        );
        for packet in sync.frame(2, now).unwrap() {
            created.extend(outbound_records(&packet).into_iter().filter_map(
                |record| match record {
                    WireRecord::Create(id, _) => Some(id),
                    _ => None,
                },
            ));
        }
        if created.contains(&1) && created.contains(&2) {
            break;
        }
    }
    assert!(y > 8., "{y}");
}

#[test]
fn a_moving_observer_sees_around_the_corner_before_reaching_it() {
    let root = profile(&wall(27., 98., 1, 0));
    let mut sync = camera_pair(&root);
    let map = collision::CollisionMap::load(root.path()).unwrap();
    let mut y = 0.;
    let start = control::clock_millis() + 1000;
    for now in (start..).step_by(20) {
        y += 0.14;
        sync.replication
            .handle_clones(2, vec![position_at(65, [0., y, 94.])], |_| true, now);
        assert!(!map.visible([0., y, 94.], [54., 0., 94.]), "late at {y}");
        if step(&mut sync, now, [54., 0., 94.]).contains(&WireRecord::Create(1, 14)) {
            break;
        }
    }
    assert!(y > 1., "{y}");
}

#[test]
fn running_into_a_wall_does_not_reveal_the_player_on_its_other_side() {
    let root = profile(&wall(27., 98., 1, 0));
    let mut sync = camera_pair(&root);
    let mut x = 40.;
    let start = control::clock_millis() + 1000;
    for now in (start..start + 3000).step_by(20) {
        x = f32::max(x - 0.14, 27.4);
        assert!(step(&mut sync, now, [x, 0., 94.]).is_empty(), "{x}");
    }
}

#[test]
fn a_player_standing_just_behind_a_corner_is_shown() {
    let root = profile(&wall(27., 98., 1, 0));
    let map = collision::CollisionMap::load(root.path()).unwrap();
    let observer = [0., 0., 94.];
    assert!(map.visible(observer, [28., 1., 94.]));
    assert!(!map.visible(observer, [28., 0.5, 94.]));
}

#[test]
fn invalid_or_occluded_camera_cannot_move_the_view_through_a_wall() {
    let root = profile(&wall(2., 98., 1, 0));
    let mut sync = camera_pair(&root);
    for payload in [
        vec![0; 41],
        vec![0x94],
        camera_payload(-1, [f32::NAN, 0., 2.]),
        camera_payload(-1, [4., 0., 0.]),
        camera_payload(2, [0., 0., 5.]),
    ] {
        sync.report_camera(2, &payload);
        assert_eq!(fog_origin(&sync, 2), Some([0., 0., 94.65]));
    }
    let mut camera = BitOutput::default();
    camera.write(3, 2);
    camera.write(19, 0);
    camera.write(19, 0);
    camera.write(19, 32);
    camera.write(20, 0);
    sync.replication.entities.get_mut(&65).unwrap().tree.nodes[30] = Some(NodeData {
        bits: camera.bytes,
        len: camera.offset,
    });
    let fallback = fog_origin(&sync, 2).unwrap();
    assert!((fallback[2] - 95.953).abs() < 0.002);
    sync.report_camera(2, &camera_payload(-1, [0., 0., 1.]));
    assert_eq!(fog_origin(&sync, 2), Some([0., 0., 95.]));
    StartupState::write(&sync.state).set_convar(b"sv_enableFogOfWar", b"false");
    sync.refresh_settings();
    assert!(sync.replication.players[&2].fog_camera.is_none());
}

fn turn_car(z: usize) -> ClientClone {
    let mut tree = SyncTree::empty(&AUTOMOBILE_TREE);
    let mut rotation = BitOutput::default();
    rotation.write(2, 3);
    for component in [1023, 1023, z] {
        rotation.write(11, component);
    }
    tree.nodes[18] = Some(NodeData {
        bits: rotation.bytes,
        len: rotation.offset,
    });
    sync_update(2, &tree)
}

#[test]
fn car_corners_keep_the_driver_in_scope_only_when_the_body_is_exposed() {
    for root in profiles(&panel(27., 0.6, 98., 1, 0)) {
        let mut sync = camera_pair(&root);
        assert!(received(&mut sync, 1).is_empty());
        let mut driver = SyncTree::empty(&PLAYER_TREE);
        driver.nodes[4] = Some(seat_node(2, 0));
        sync.route(
            1,
            &clone_wire(&[
                land_entity(2, 0, 2),
                vehicle_position_update(Some(513)),
                sync_update(1, &driver),
                turn_car(1023),
            ]),
        )
        .unwrap();
        assert_eq!(sync.replication.player_vehicle(1), Some(2));
        let visible = received(&mut sync, 2);
        for id in [1, 2] {
            assert!(visible.contains(&WireRecord::Create(id, 14)), "{visible:?}");
        }
        acknowledge(&mut sync, 1, &[1, 2]);
        assert!(sync.game_event_in_scope(1, 2));
        sync.route(1, &clone_wire(&[turn_car(2047)])).unwrap();
        let hidden = received(&mut sync, 20);
        for id in [1, 2] {
            assert!(hidden.contains(&WireRecord::Cull(id, 14)), "{hidden:?}");
        }
        assert!(!sync.game_event_in_scope(1, 2));
        sync.route(1, &clone_wire(&[turn_car(1023)])).unwrap();
        let visible = received(&mut sync, 21);
        for id in [1, 2] {
            assert!(visible.contains(&WireRecord::Create(id, 14)), "{visible:?}");
        }
        acknowledge(&mut sync, 1, &[1, 2]);
        assert!(sync.game_event_in_scope(1, 2));
    }
}

#[test]
fn a_virtual_bumper_cannot_poke_through_a_wall() {
    let root = profile(&wall(53.5, 98., 1, 0));
    let map = collision::CollisionMap::load(root.path()).unwrap();
    assert!(!map.target_visible([0., 0., 94.65], [54., 0., 94.], Some(90.)));
}

#[test]
fn car_and_occupants_follow_the_vehicle_across_cover_and_use_its_camera() {
    for root in profiles(&wall(27., 95., 1, 0)) {
        let mut sync = camera_pair(&root);
        sync.route(
            1,
            &clone_wire(&[
                land_entity(2, 0, 2),
                vehicle_position_update(Some(513)),
                position(1, 512),
            ]),
        )
        .unwrap();
        sit(&mut sync.replication, 1, 2, 0);
        assert_eq!(sync.replication.player_vehicle(1), Some(2));
        assert!(received(&mut sync, 1).is_empty());
        sync.report_camera(1, &camera_payload(-1, [0., 0., 3.]));
        assert_eq!(fog_origin(&sync, 1), Some([54., 0., 94.65]));
        sync.report_camera(1, &camera_payload(2, [0., 0., 3.]));
        let records: Vec<_> = sync
            .frame(1, 120)
            .unwrap()
            .iter()
            .flat_map(|p| outbound_records(p))
            .collect();
        assert!(records.contains(&WireRecord::Create(65, 14)));
        sync.route(1, &clone_wire(&[vehicle_position_update(Some(512))]))
            .unwrap();
        let visible = received(&mut sync, 2);
        for id in [1, 2] {
            assert!(visible.contains(&WireRecord::Create(id, 14)));
        }
        sync.route(1, &clone_wire(&[vehicle_position_update(Some(513))]))
            .unwrap();
        let hidden = received(&mut sync, 3);
        for id in [1, 2] {
            assert!(hidden.contains(&WireRecord::Cull(id, 14)), "{hidden:?}");
        }
    }
}

#[test]
fn only_large_vehicles_get_a_far_camera() {
    let (mut sync, _) = big_world(8);
    for (id, model) in [(130, "blista"), (131, "bus")] {
        let hash = crate::hash::rage_hash(model.bytes()) as usize;
        sync.handle(
            1,
            ClientPacket::Clones(vec![automobile(id, hash, 5, 0)]),
            |_| true,
        )
        .unwrap();
    }
    let distance = |id| scope::CameraReach::of(sync.entities.get(&id)).distance;
    assert_eq!(
        [distance(1000), distance(130), distance(131)],
        [6.5, 14., 30.]
    );
}

#[test]
fn hidden_players_disappear_for_everyone_and_script_bypass_ignores_cover() {
    let root = profile(&wall(27., 98., 1, 0));
    let (mut sync, world) = big_world(8);
    sync.settings.fog_of_war = true;
    sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
    sync.handle(
        1,
        ClientPacket::Clones(vec![automobile(130, 0x1234, 5, 0)]),
        |_| true,
    )
    .unwrap();
    assert!(world.resolve_creation(world.entity_for_object(130).unwrap().handle, true));
    set_position(
        &mut sync.entities.get_mut(&130).unwrap().tree,
        16,
        17,
        513,
        false,
    );
    sit(&mut sync, 1, 130, 0);
    sit(&mut sync, 2, 130, 1);
    let mut now = 0;
    let mut tick = |sync: &mut Replication| {
        now += 60;
        let index = sync.spatial_index();
        let occupied = sync.occupied_vehicles();
        for id in [1, 3, 4] {
            sync.frame_for_tick(id, now, None, &occupied, index.as_ref())
                .unwrap();
        }
    };
    world.set_player_visibility(3, true, true);
    tick(&mut sync);
    assert!(sync.player_relevant_to(1, 3) && sync.player_relevant_to(2, 3));
    assert!(sync.players[&3].visible.contains_key(&130));
    assert!(!sync.player_relevant_to(1, 4) && !sync.player_relevant_to(3, 1));

    world.set_player_visibility(1, false, false);
    tick(&mut sync);
    assert!(!sync.player_relevant_to(1, 3));
    assert!(sync.player_relevant_to(2, 3));
    assert!(sync.players[&3].visible.contains_key(&130));

    world.set_player_visibility(2, false, false);
    tick(&mut sync);
    assert!(!sync.player_relevant_to(2, 3));
    assert!(!sync.players[&3].visible.contains_key(&130));

    sync.settings.fog_of_war = false;
    tick(&mut sync);
    assert!(!sync.player_relevant_to(1, 3) && !sync.player_relevant_to(1, 4));
    assert!(sync.player_relevant_to(3, 1) && sync.player_relevant_to(3, 4));

    for player in sync.players.values_mut() {
        player.pending_removals.clear();
    }
    world.set_player_visibility(1, true, false);
    tick(&mut sync);
    assert!(sync.player_relevant_to(1, 3) && sync.player_relevant_to(1, 4));
    world.set_player_visibility(1, false, true);
    world.remove_player(1);
    assert!(!world.read().player_hidden(1) && !world.read().bypasses_fog(1));
}

#[test]
fn damage_from_an_unseen_player_reaches_the_victim_and_nothing_else_does() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    for (player, object) in [(1, 1), (2, 65)] {
        sync.route(
            player,
            &clone_wire(&[create(object), position(object, 512)]),
        )
        .unwrap();
    }
    world.set_player_visibility(1, false, false);
    received(&mut sync, 1);
    received(&mut sync, 2);
    let event = |name: &str, target: u16| {
        let mut body = vec![1];
        body.extend(target.to_le_bytes());
        body.extend(crate::hash::rage_hash(name.bytes()).to_le_bytes());
        body.extend([1, 0, 0, 192]);
        body.extend([0; 32]);
        body
    };
    let routed = |sync: &OneSync, sender: u16, name: &str, target: u16| {
        let body = event(name, target);
        let event = sync.read_game_event(sender, &body).unwrap();
        sync.can_route_game_event(sender, target, &event, None)
    };
    assert!(!sync.game_event_in_scope(1, 2));
    for name in ["WEAPON_DAMAGE_EVENT", "EXPLOSION_EVENT", "FIRE_EVENT"] {
        assert!(routed(&sync, 1, name, 2), "{name}");
    }
    assert!(!routed(&sync, 1, "NETWORK_PLAY_SOUND_EVENT", 2));

    world.set_player_bucket(1, 7);
    assert!(!routed(&sync, 1, "WEAPON_DAMAGE_EVENT", 2));
    world.set_player_bucket(1, 0);
    world.set_player_visibility(1, true, false);
    assert!(!routed(&sync, 1, "WEAPON_DAMAGE_EVENT", 2));

    world.set_player_visibility(1, false, false);
    sync.replication.big = true;
    assert!(routed(&sync, 1, "WEAPON_DAMAGE_EVENT", 2));
    sync.route(1, &clone_wire(&[position(1, 700)])).unwrap();
    assert!(!routed(&sync, 1, "WEAPON_DAMAGE_EVENT", 2));
}

#[test]
fn hits_from_an_unseen_player_are_handed_to_the_script_of_the_victim() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    for (player, object) in [(1, 1), (2, 65)] {
        sync.route(
            player,
            &clone_wire(&[create(object), position(object, 512)]),
        )
        .unwrap();
    }
    received(&mut sync, 1);
    received(&mut sync, 2);
    let mut hit = vec![1, 2, 0];
    hit.extend(crate::hash::rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
    hit.extend([1, 0, 0]);
    let mut vehicle_hit = hit.clone();
    hit.extend(crate::server::onesync::HEADSHOT);
    vehicle_hit.extend([0; 32]);
    let unseen = |sync: &OneSync, body: &[u8]| {
        let event = sync.read_game_event(1, body).unwrap();
        sync.unseen_hit(1, 2, &event)
    };
    assert_eq!(unseen(&sync, &hit), None);
    world.set_player_visibility(1, false, false);
    received(&mut sync, 2);
    let found = unseen(&sync, &hit).unwrap();
    assert_eq!((found.damage, found.kills), (457, true));
    assert_eq!(unseen(&sync, &vehicle_hit), None);
}

#[test]
fn an_unseen_player_can_still_use_the_vehicle_of_another_player() {
    let world = ScriptWorld::default();
    let mut sync = wire_pair(Some(&world));
    for (player, object) in [(1, 1), (2, 65)] {
        let mut records = vec![create(object), position(object, 512)];
        if player == 2 {
            records.push(automobile(66, 100, 7, 0));
        }
        sync.route(player, &clone_wire(&records)).unwrap();
    }
    for object in [1, 65, 66] {
        world.resolve_creation(world.entity_for_object(object).unwrap().handle, true);
    }
    for frame in 1..=2 {
        for player in [1, 2] {
            sync.frame(player, frame * 60).unwrap();
        }
    }
    let routed = |sync: &OneSync, name: &str| {
        let mut body = vec![1, 2, 0];
        body.extend(crate::hash::rage_hash(name.bytes()).to_le_bytes());
        body.extend([1, 0, 0]);
        body.extend(((66_u16) << 3).to_be_bytes());
        body.extend([0; 32]);
        let event = sync.read_game_event(1, &body).unwrap();
        sync.can_route_game_event(1, 2, &event, None)
    };
    let names = ["REQUEST_CONTROL_EVENT", "VEHICLE_COMPONENT_CONTROL_EVENT"];
    let visible = names.map(|name| routed(&sync, name));
    world.set_player_visibility(1, false, false);
    for frame in 3..=4 {
        for player in [1, 2] {
            sync.frame(player, frame * 60).unwrap();
        }
    }
    let hidden = names.map(|name| routed(&sync, name));
    assert_eq!((visible, hidden), ([true; 2], [true; 2]));

    assert!(sync.replication.can_take_over(1, 2, 66));
    sync.take_over(1, 2, 66);
    assert!(sync.replication.owns(1, 66) && !sync.replication.owns(2, 66));
    assert!(!sync.replication.can_take_over(1, 2, 66));
}

#[test]
fn indexed_seats_use_live_vehicle_coordinates_for_driver_and_passenger() {
    let root = profile(&wall(27., 98., 1, 0));
    let (mut sync, world) = big_world(128);
    sync.settings.fog_of_war = true;
    sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
    sync.handle(
        1,
        ClientPacket::Clones(vec![automobile(130, 0x1234, 5, 0)]),
        |_| true,
    )
    .unwrap();
    assert!(world.resolve_creation(world.entity_for_object(130).unwrap().handle, true));
    set_position(
        &mut sync.entities.get_mut(&130).unwrap().tree,
        16,
        17,
        513,
        false,
    );
    receives_car(&mut sync, 2, 130);
    sit(&mut sync, 1, 130, 0);
    sit(&mut sync, 2, 130, 1);
    let index = sync.spatial_index().unwrap();
    for id in [1, 2, 130] {
        assert_eq!(index.position(id), Some([54., 0., 94.]));
    }
    let occupied = sync.occupied_vehicles();
    for id in [2, 3] {
        sync.frame_for_tick(id, 60, None, &occupied, Some(&index))
            .unwrap();
    }
    assert!(sync.player_relevant_to(1, 2));
    assert!(!sync.player_relevant_to(1, 3));
    assert!(!sync.player_relevant_to(2, 3));
    assert!(!sync.players[&3].visible.contains_key(&130));
    assert!(sync.players[&2].visible.contains_key(&130));
}

#[test]
fn shared_tick_lookups_match_separate_decoding_in_small_worlds() {
    let root = profile(&wall(27., 98., 1, 0));
    let build = |big| {
        let (mut sync, world) = big_world(8);
        sync.big = big;
        sync.settings.fog_of_war = true;
        sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
        sync.handle(
            1,
            ClientPacket::Clones(vec![automobile(20, 0x1234, 5, 0)]),
            |_| true,
        )
        .unwrap();
        assert!(world.resolve_creation(world.entity_for_object(20).unwrap().handle, true));
        (sync, world)
    };
    for big in [false, true] {
        let (mut shared, _shared_world) = build(big);
        let (mut separate, _separate_world) = build(big);
        for step in 1..=8 {
            for sync in [&mut shared, &mut separate] {
                for id in 1..=8 {
                    let sector = 512 + usize::from(id + step) % 2;
                    let tree = &mut sync.entities.get_mut(&id).unwrap().tree;
                    set_position(tree, 28, 29, sector, true);
                }
                let car = &mut sync.entities.get_mut(&20).unwrap().tree;
                set_position(car, 16, 17, 512 + usize::from(step / 2) % 2, false);
                if step == 3 {
                    sit(sync, 1, 20, 0);
                    sit(sync, 2, 20, 1);
                }
            }
            let mut occupied = BTreeSet::new();
            let now = u64::from(step) * 1000;
            shared.process_tick(now - 600, None, &mut occupied);
            separate.process_tick(now - 600, None, &mut BTreeSet::new());
            assert_eq!(occupied.contains(&20), step >= 3);
            let index = shared.spatial_index().unwrap();
            for id in 1..=8 {
                assert_eq!(
                    shared.frame_for_tick(id, now, None, &occupied, Some(&index)),
                    separate.frame(id, now),
                    "big {big}, step {step}, player {id}"
                );
                assert!(
                    shared.players[&id]
                        .visible
                        .keys()
                        .eq(separate.players[&id].visible.keys())
                );
            }
            assert!(shared.player_relevant_to(4, 6));
            assert!(!shared.player_relevant_to(4, 5));
        }
    }
}

fn acknowledge(sync: &mut OneSync, kind: usize, objects: &[usize]) {
    let mut bits = BitOutput::default();
    for &object in objects {
        bits.write(3, kind);
        bits.write(13, object);
        bits.write(16, 14);
    }
    sync.route(2, &client_wire("netacks", bits));
}

#[test]
fn hidden_players_stop_streaming_and_reenter_after_the_removal() {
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
                .initialize_settings(&mut StartupState::write(&sync.state))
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
            assert!(slot_changes(&mut sync.replication, 2).is_empty());
            sync.route(1, &clone_wire(&[position(1, 512)])).unwrap();
            assert!(received(&mut sync, 3).contains(&WireRecord::Create(1, 14)));
            acknowledge(&mut sync, 1, &[1]);
            assert!(sync.game_event_in_scope(1, 2));
            let updates = sync.state_bag_updates(2, &mut sent);
            assert_eq!(updates.len(), 2);
            for update in updates {
                update.mark_sent(&mut sent);
            }
            sync.route(1, &clone_wire(&[position(1, 513)])).unwrap();
            assert_eq!(received(&mut sync, 4), [WireRecord::Cull(1, 14)]);
            assert!(!sync.game_event_in_scope(1, 2));
            assert!(world.set_state_bag(b"entity:1", b"key", &[2], true));
            assert!(sync.state_bag_updates(2, &mut sent).is_empty());
            assert!(world.player_ped(1).is_some());
            StartupState::write(&sync.state).set_convar(b"sv_enableFogOfWar", b"false");
            sync.refresh_settings();
            let mut records = received(&mut sync, 5);
            if arq {
                assert!(records.iter().all(|r| matches!(r, WireRecord::Cull(1, 14))));
                acknowledge(&mut sync, 3, &[1]);
                records = received(&mut sync, 6);
            }
            assert!(records.contains(&WireRecord::Create(1, 14)));
            acknowledge(&mut sync, 1, &[1]);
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
