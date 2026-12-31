use super::*;

const HOUSE: f32 = 40.;

fn tick(sync: &mut OneSync, now: u64) -> Vec<WireRecord> {
    sync.replication
        .process_tick(now, None, &mut BTreeSet::new());
    sync.frame(2, now)
        .unwrap()
        .iter()
        .flat_map(|packet| outbound_records(packet))
        .collect()
}

fn walk(sync: &mut OneSync, now: u64, position: [f32; 3]) -> Vec<WireRecord> {
    sync.replication
        .handle_clones(2, vec![position_at(65, position)], |_| true, now);
    tick(sync, now)
}

fn begin(root: &tempfile::TempDir) -> (OneSync, u64) {
    let mut sync = camera_pair(root);
    let now = control::clock_millis() + 1000;
    for step in 0..50 {
        assert!(walk(&mut sync, now + step * 20, [0., 0., 94.]).is_empty());
    }
    (sync, now + 1000)
}

fn shows_target(records: &[WireRecord]) -> bool {
    records.contains(&WireRecord::Create(1, 14))
}

#[test]
fn a_claimed_seat_in_a_hidden_car_reveals_neither_the_car_nor_its_driver() {
    let root = profile(&panel(27., HOUSE, 98., 1, 0));
    let (mut sync, now) = begin(&root);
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
    let mut passenger = SyncTree::empty(&PLAYER_TREE);
    passenger.nodes[4] = Some(seat_node(2, 1));
    for step in 0..100 {
        let now = now + step * 20;
        sync.replication
            .handle_clones(2, vec![sync_update(65, &passenger)], |_| true, now);
        assert_eq!(tick(&mut sync, now), []);
    }
}

#[test]
fn a_reported_camera_stays_where_the_game_can_place_it() {
    let root = profile(&panel(27., HOUSE, 97., 1, 0));
    let (mut sync, _) = begin(&root);
    for (offset, limited) in [
        ([0., 0., 7.5], [0., 0., 100.]),
        ([7.5, 0., 0.], [6.5, 0., 94.]),
        ([0., 0., 6.5], [0., 0., 100.]),
        ([1000., 0., 0.], [6.5, 0., 94.]),
        ([0., 0., f32::MAX], [0., 0., 100.]),
    ] {
        sync.report_camera(2, &camera_payload(-1, offset));
        assert_eq!(fog_origin(&sync, 2), Some(limited), "{offset:?}");
    }
    sync.report_camera(2, &camera_payload(-1, [-4., 0., 2.5]));
    assert_eq!(fog_origin(&sync, 2), Some([-4., 0., 96.5]));

    sync.route(
        2,
        &clone_wire(&[land_entity(70, 0, 2), car_at(70, [0., 0., 94.])]),
    )
    .unwrap();
    sit(&mut sync.replication, 65, 70, 0);
    for (offset, limited) in [
        ([0., 0., 19.], [0., 0., 107.]),
        ([19., 0., 0.], [14., 0., 94.]),
    ] {
        sync.report_camera(2, &camera_payload(70, offset));
        assert_eq!(fog_origin(&sync, 2), Some(limited), "{offset:?}");
    }
    sync.report_camera(2, &camera_payload(70, [-9., 0., 4.]));
    assert_eq!(fog_origin(&sync, 2), Some([-9., 0., 98.]));
}

fn board(sync: &mut OneSync, entity_type: u8) {
    let (tree, sector) = match entity_type {
        4 => (&HELICOPTER_TREE, 16),
        9 => (&PLANE_TREE, 16),
        _ => (&AUTOMOBILE_TREE, 16),
    };
    let mut vehicle = SyncTree::empty(tree);
    place(&mut vehicle, sector, sector + 1, false, [0., 0., 94.]);
    let fields = if entity_type == 0 { 2 } else { 1 };
    sync.route(
        2,
        &clone_wire(&[
            land_entity(70, entity_type, fields),
            sync_update(70, &vehicle),
        ]),
    )
    .unwrap();
    sit(&mut sync.replication, 65, 70, 0);
    assert_eq!(sync.replication.trusted_vehicle(2), Some(70));
}

const TRUCK: u8 = 0;
const HELICOPTER: u8 = 4;
const PLANE: u8 = 9;

#[test]
fn a_far_camera_in_a_large_vehicle_still_sees_over_a_wall() {
    let root = profile(&panel(27., HOUSE, 96.5, 1, 0));
    for (vehicle, offset) in [
        (TRUCK, [-18., 0., 9.]),
        (HELICOPTER, [-26., 0., 12.]),
        (PLANE, [-45., 0., 16.]),
    ] {
        let (mut sync, now) = begin(&root);
        board(&mut sync, vehicle);
        assert!(!shows_target(&tick(&mut sync, now)), "{vehicle}");
        sync.report_camera(2, &camera_payload(70, offset));
        let records = [20, 40, 60, 80]
            .map(|step| tick(&mut sync, now + step))
            .concat();
        assert!(shows_target(&records), "{vehicle}");
    }
}

#[test]
fn a_camera_a_kilometer_away_gains_nothing_beyond_the_limit() {
    let root = profile(&panel(27., HOUSE, 180., 1, 0));
    for (vehicle, distance, height) in
        [(TRUCK, 14., 13.), (HELICOPTER, 36., 32.), (PLANE, 75., 66.)]
    {
        let (mut sync, now) = begin(&root);
        board(&mut sync, vehicle);
        for offset in [
            [0., 0., 1000.],
            [-1000., 0., 0.],
            [0., 1000., 1000.],
            [1000., 0., 1000.],
        ] {
            sync.report_camera(2, &camera_payload(70, offset));
            let [x, y, z] = fog_origin(&sync, 2).unwrap();
            assert!(x.hypot(y).hypot(z - 94.) <= distance + 0.01, "{offset:?}");
            assert!(z - 94. <= height + 0.01, "{offset:?}");
            for step in 0..5 {
                assert!(!shows_target(&tick(&mut sync, now + step * 20)));
            }
        }
    }
}

#[test]
fn a_far_camera_behind_a_wall_leaves_only_the_eyes_of_the_player() {
    let root = profile(&panel(5., HOUSE, 125., 1, 0));
    for vehicle in [TRUCK, HELICOPTER, PLANE] {
        let (mut sync, _) = begin(&root);
        board(&mut sync, vehicle);
        for offset in [[18., 0., 3.], [1000., 0., 0.]] {
            sync.report_camera(2, &camera_payload(70, offset));
            assert_eq!(fog_origin(&sync, 2), Some([0., 0., 94.65]), "{offset:?}");
        }
    }
}

#[test]
fn a_synced_camera_has_the_same_limit() {
    let root = profile(&panel(27., HOUSE, 97., 1, 0));
    let (mut sync, _) = begin(&root);
    let mut camera = BitOutput::default();
    camera.write(3, 2);
    camera.write(19, 0);
    camera.write(19, 0);
    camera.write(19, 492);
    camera.write(20, 0);
    sync.replication.entities.get_mut(&65).unwrap().tree.nodes[30] = Some(NodeData {
        bits: camera.bytes,
        len: camera.offset,
    });
    assert_eq!(fog_origin(&sync, 2), Some([0., 0., 100.]));
}

#[test]
fn blinking_to_the_other_side_of_a_wall_reveals_nobody() {
    let root = profile(&panel(27., HOUSE, 98., 1, 0));
    for (away, stay) in [(1, 400.), (3, 60.), (10, 50.)] {
        let (mut sync, now) = begin(&root);
        for step in 0..200 {
            let x = if step % (away + 10) < away { stay } else { 0. };
            let records = walk(&mut sync, now + step * 20, [x, 0., 94.]);
            assert!(!shows_target(&records), "{away} {stay}");
        }
    }
}

#[test]
fn a_real_teleport_shows_the_players_there_after_a_short_wait() {
    let root = profile(&panel(27., HOUSE, 98., 1, 0));
    let (mut sync, now) = begin(&root);
    let shown = (0..100)
        .map(|step| step * 20)
        .find(|elapsed| shows_target(&walk(&mut sync, now + elapsed, [50., 0., 94.])));
    assert!((350..=450).contains(&shown.unwrap()), "{shown:?}");
}

#[test]
fn a_step_through_a_wall_counts_as_a_teleport_but_open_ground_does_not() {
    let root = profile(&panel(27., HOUSE, 98., 1, 0));
    for (from, to, settled) in [(24., 30., false), (28., 34., true), (28., 60., false)] {
        let mut sync = camera_pair(&root);
        let now = control::clock_millis() + 1000;
        walk(&mut sync, now, [from, 0., 94.]);
        walk(&mut sync, now + 200, [to, 0., 94.]);
        let recipient = sync.replication.recipient(2, None, now + 200);
        assert_eq!(recipient.settled, settled, "{from} {to}");
    }
}

#[test]
fn a_passenger_who_got_into_a_visible_car_keeps_the_driver_behind_cover() {
    let root = profile(&panel(27., HOUSE, 98., 1, 0));
    let (mut sync, now) = begin(&root);
    let mut driver = SyncTree::empty(&PLAYER_TREE);
    driver.nodes[4] = Some(seat_node(2, 0));
    sync.route(
        1,
        &clone_wire(&[
            land_entity(2, 0, 2),
            car_at(2, [2., 0., 94.]),
            sync_update(1, &driver),
        ]),
    )
    .unwrap();
    let records = [0, 20, 40, 60]
        .map(|step| tick(&mut sync, now + step))
        .concat();
    for id in [1, 2] {
        assert!(records.contains(&WireRecord::Create(id, 14)), "{records:?}");
    }
    acknowledge(&mut sync, 1, &[1, 2]);
    let mut passenger = SyncTree::empty(&PLAYER_TREE);
    passenger.nodes[4] = Some(seat_node(2, 1));
    for step in 5..200 {
        let now = now + step * 20;
        let car = car_at(2, [2. + step as f32 * 0.4, 0., 94.]);
        sync.replication.handle_clones(1, vec![car], |_| true, now);
        sync.replication
            .handle_clones(2, vec![sync_update(65, &passenger)], |_| true, now);
        let records = tick(&mut sync, now);
        for id in [1, 2] {
            assert!(!records.contains(&WireRecord::Cull(id, 14)), "{step}");
        }
        assert!(sync.replication.recipient(2, None, now).settled);
    }
    assert!(sync.game_event_in_scope(1, 2));
}

#[test]
fn an_outdated_position_for_a_moment_does_not_hide_visible_players() {
    let root = profile(&panel(80., HOUSE, 98., 1, 0));
    for away in [1, 3] {
        let mut sync = camera_pair(&root);
        let now = control::clock_millis() + 1000;
        assert!(shows_target(&walk(&mut sync, now, [0., 0., 94.])));
        acknowledge(&mut sync, 1, &[1]);
        for step in 1..150 {
            let y = if (50..50 + away).contains(&step) {
                400.
            } else {
                0.
            };
            let records = walk(&mut sync, now + step * 20, [0., y, 94.]);
            assert!(!records.contains(&WireRecord::Cull(1, 14)), "{away} {step}");
        }
    }
}

#[test]
fn a_forged_running_speed_cannot_push_the_view_past_the_end_of_a_wall() {
    let root = profile(&panel(27., 12., 98., 1, 0));
    let (mut sync, now) = begin(&root);
    sync.replication.report_latency(2, 5000);
    for step in 0..200 {
        let y = if step / 5 % 2 == 0 { 3.5 } else { 0. };
        let records = walk(&mut sync, now + step * 20, [2., y, 94.]);
        assert!(!shows_target(&records), "{step}");
    }
}
