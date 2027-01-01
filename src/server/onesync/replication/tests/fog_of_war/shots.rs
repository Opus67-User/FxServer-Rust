use super::*;
use crate::server::onesync::replication::ShotThroughWall;

const SHOOTER: [f32; 3] = [0., 0., 94.];
const VICTIM: [f32; 3] = [50., 0., 94.];
const PISTOL: u32 = 0x1b06_d571;
const START: u64 = 1_000_000;

struct Range {
    sync: Replication,
    world: ScriptWorld,
    now: u64,
    places: [[f32; 3]; 2],
}

fn block(from: f32, to: f32, half_width: f32) -> Vec<u8> {
    [from, to].map(|x| panel(x, half_width, 99., 1, 0)).concat()
}

impl Range {
    fn new(records: &[u8]) -> Self {
        let root = profile(records);
        let (mut sync, world) = big_world(2);
        sync.collision = Some(collision::CollisionMap::load(root.path()).unwrap());
        sync.settings.shot_check = true;
        let mut range = Self {
            sync,
            world,
            now: START,
            places: [SHOOTER, VICTIM],
        };
        range.stay(1500);
        range
    }

    fn stay(&mut self, millis: u64) {
        for _ in 0..millis / 20 {
            self.now += 20;
            for (id, position) in (1..).zip(self.places) {
                self.sync
                    .handle_clones(id, vec![position_at(id, position)], |_| true, self.now);
            }
            self.sync.follow_players(self.now);
        }
    }

    fn walk(&mut self, player: usize, y: f32) {
        let step = 0.14 * (y - self.places[player][1]).signum();
        while (self.places[player][1] - y).abs() > 0.1 {
            self.places[player][1] += step;
            self.stay(20);
        }
    }

    fn shoot(&mut self) -> Option<ShotThroughWall> {
        self.sync.shot_through_wall(1, 2, PISTOL, self.now)
    }
}

#[test]
fn a_hit_is_reported_only_when_a_solid_wall_covers_every_line() {
    for (records, reported) in [
        (block(25., 26., 8.), true),
        (block(100., 101., 8.), false),
        (block(25., 25.2, 8.), false),
        (panel(25., 8., 99., 1, 0), false),
        (block(25., 26., 0.4), false),
        ([25., 26.].map(|x| panel(x, 8., 94.5, 1, 0)).concat(), false),
        (
            [25., 26.].map(|x| panel(x, 8., 99., 113, 0)).concat(),
            false,
        ),
    ] {
        assert_eq!(Range::new(&records).shoot().is_some(), reported);
    }
    let mut range = Range::new(&block(25., 26., 8.));
    let first = range.shoot().unwrap();
    assert_eq!((first.shooter, first.victim, first.weapon), (1, 2, PISTOL));
    assert!((first.distance - 50.).abs() < 0.11);
    assert!((first.count, first.announce) == (1, true));
    let second = range.shoot().unwrap();
    assert!((second.count, second.announce) == (2, false));
    range.stay(10_000);
    let later = range.shoot().unwrap();
    assert!((later.count, later.announce) == (3, true));
}

#[test]
fn a_victim_who_was_in_the_open_when_the_shot_was_fired_is_not_reported() {
    let mut range = Range::new(&block(25., 26., 3.));
    assert!(range.shoot().is_some());
    range.walk(1, 9.);
    range.stay(1500);
    assert!(range.shoot().is_none());
    range.walk(1, 5.6);
    range.walk(1, 4.);
    assert!(range.shoot().is_none());
    range.stay(1500);
    assert!(range.shoot().is_some());
}

#[test]
fn a_shooter_who_leans_round_a_corner_is_not_reported() {
    let mut range = Range::new(&block(1., 2., 3.));
    assert!(range.shoot().is_some());
    range.walk(0, 2.6);
    range.stay(1500);
    assert!(range.shoot().is_none());
}

#[test]
fn a_slow_connection_widens_the_checked_time() {
    let mut range = Range::new(&block(25., 26., 3.));
    range.walk(1, 5.6);
    range.walk(1, 4.);
    range.stay(400);
    range.sync.report_latency(1, 300);
    range.sync.report_latency(2, 300);
    assert!(range.shoot().is_none());
    range.sync.report_latency(1, 50);
    range.sync.report_latency(2, 50);
    assert!(range.shoot().is_some());
    range.sync.report_latency(1, 5000);
    assert!(range.shoot().is_none());
}

#[test]
fn a_teleport_a_bucket_change_or_a_vehicle_starts_a_new_history() {
    let wall = block(25., 26., 40.);
    let mut range = Range::new(&wall);
    range.places[1][1] = 20.;
    range.stay(100);
    assert!(range.shoot().is_none());
    range.stay(1000);
    assert!(range.shoot().is_some());

    range.world.set_player_bucket(2, 7);
    range.stay(100);
    assert!(range.shoot().is_none());
    range.stay(1000);
    assert!(range.shoot().is_some());

    sit(&mut range.sync, 2, 130, 0);
    assert!(range.shoot().is_none());
    range.stay(1000);
    assert!(range.shoot().is_none());
}

#[test]
fn a_shooter_gets_a_few_checks_each_second() {
    let mut range = Range::new(&block(25., 26., 8.));
    let hits = |range: &mut Range| (0..300).filter_map(|_| range.shoot()).count();
    range.stay(500);
    assert_eq!(hits(&mut range), 4);
    range.stay(1000);
    assert_eq!(hits(&mut range), 4);
}

#[test]
fn nothing_is_kept_or_reported_while_the_check_is_off() {
    let mut range = Range::new(&block(25., 26., 8.));
    range.sync.update_settings(ReplicationSettings::default());
    assert!(range.shoot().is_none());
    range.stay(1500);
    range.sync.update_settings(ReplicationSettings {
        shot_check: true,
        ..Default::default()
    });
    assert!(range.shoot().is_none());
    range.stay(1500);
    assert!(range.shoot().is_some());
}

#[test]
fn the_map_of_the_shot_check_hides_nobody() {
    let root = profile(&block(25., 26., 8.));
    let mut sync = wire_pair(None);
    {
        let mut state = StartupState::write(&sync.state);
        state.server_root = root.path().to_owned();
        state.set_convar(b"sv_shotCheck", b"1");
    }
    sync.load_map_for_test().unwrap();
    assert!(sync.replication.collision.is_some() && !sync.fog_enabled());
    let start = control::clock_millis() - 1000;
    for (player, object, place) in [(1, 1, SHOOTER), (2, 65, VICTIM)] {
        let records = vec![create(object), position_at(object, place)];
        sync.replication
            .handle_clones(player, records, |_| true, start);
    }
    assert!(received(&mut sync, 1).contains(&WireRecord::Create(1, 14)));
    acknowledge(&mut sync, 1, &[1]);
    for step in 0..=10 {
        sync.process_world(start + step * 100);
    }
    let shot = |sync: &mut OneSync, weapon: u32, reply: u8| {
        let mut body = vec![1, 2, 0];
        body.extend(crate::hash::rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
        body.extend([1, 0, reply]);
        let mut bits = BitOutput::default();
        bits.write(2, 3);
        bits.write(32, weapon as usize);
        bits.write(32, 0);
        body.extend(bits.bytes);
        body.extend([0; 16]);
        let event = sync.read_game_event(1, &body).unwrap();
        sync.shot_through_wall(1, 2, &event).is_some()
    };
    for name in [
        "weapon_unarmed",
        "weapon_grenade",
        "weapon_rpg",
        "weapon_run_over_by_car",
        "weapon_fall",
        "weapon_my_addon_rifle",
    ] {
        assert!(!shot(&mut sync, crate::hash::rage_hash(name.bytes()), 0));
    }
    assert!(!shot(&mut sync, PISTOL, 1));
    assert!(shot(&mut sync, PISTOL, 0));

    StartupState::write(&sync.state).set_convar(b"sv_shotCheck", b"false");
    sync.refresh_settings();
    assert!(!shot(&mut sync, PISTOL, 0));
}

#[test]
fn turning_the_shot_check_on_without_a_map_turns_it_off_again() {
    let mut sync = OneSync::for_test(2);
    StartupState::write(&sync.state).set_convar(b"sv_shotCheck", b"true");
    sync.refresh_settings();
    assert!(!sync.replication.settings.shot_check);
    assert_eq!(
        StartupState::read(&sync.state).text_convar("sv_shotCheck"),
        "false"
    );
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn shot_check_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let mut range = Range::new(&block(25., 26., 8.));
    range.sync.collision = Some(collision::CollisionMap::load(root.as_ref()).unwrap());
    for id in [1, 2] {
        range.sync.report_latency(id, 350);
    }
    let mut times = Vec::new();
    let mut reported = 0;
    for spot in 0..300_u16 {
        let x = f32::from(spot % 20) * 35. - 200.;
        let y = f32::from(spot / 20) * 60. - 1500.;
        range.places = [[x, y, 32.], [x + 40., y + 15., 32.]];
        range.stay(400);
        for step in 0..12_u8 {
            for place in &mut range.places {
                place[1] += if step < 6 { 0.7 } else { -0.7 };
            }
            range.stay(100);
        }
        let started = std::time::Instant::now();
        reported += u32::from(range.shoot().is_some());
        times.push(started.elapsed().as_micros());
    }
    times.sort_unstable();
    println!(
        "SHOTS reported={reported} p50={} p90={} p99={} max={} us",
        times[150], times[270], times[297], times[299]
    );
}
