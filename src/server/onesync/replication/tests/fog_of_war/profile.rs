use super::{
    ClientPacket, automobile, big_world, car_at,
    collision::{CollisionMap, MapCollision},
    position_at, set_position, sit,
};
use std::{path::Path, time::Instant};

const SITES: [[f32; 3]; 12] = [
    [195., -934., 31.],
    [304., -980., 36.8],
    [-915., -1138., 2.],
    [-270., 6217., 31.],
    [1650., 3600., 35.],
    [1885., 2577., 45.],
    [440., -984., 31.],
    [1205., -1250., 35.],
    [-1045., -2750., 21.],
    [-635., -235., 39.],
    [-420., 1160., 326.],
    [-1110., 4900., 216.],
];

fn measure(
    map: &CollisionMap,
    name: &str,
    sites: &[[f32; 3]],
    width: usize,
    spacing: f32,
    moving: bool,
) {
    let count = width * width;
    let mut elapsed = Vec::new();
    let mut visible = 0u64;
    let mut hash = 0u64;
    for frame in 0..30 {
        let start = Instant::now();
        for [x, y, z] in sites {
            let at = |i: usize| {
                let step = if moving { (frame as f32) * 0.13 } else { 0. };
                let offset = (width - 1) as f32 * 0.5;
                [
                    x + (i % width) as f32 * spacing - offset * spacing + step,
                    y + (i / width) as f32 * spacing - offset * spacing
                        + if i.is_multiple_of(2) { step } else { -step },
                    *z,
                ]
            };
            for i in 0..count {
                for j in 0..count {
                    if i != j {
                        let found = u64::from(map.visible(at(i), at(j)));
                        hash = hash.wrapping_mul(0x100000001b3) ^ found;
                        visible += found;
                    }
                }
            }
        }
        elapsed.push(start.elapsed().as_micros());
    }
    let first = elapsed.remove(0);
    elapsed.sort_unstable();
    println!(
        "FOG_QUERY {name} pairs={} visible={visible} hash={hash:016x} first_us={first} median_us={} p95_us={} max_us={}",
        count * (count - 1) * sites.len(),
        elapsed[14],
        elapsed[27],
        elapsed[28]
    );
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn camera_above_the_mountain_ledge_opens_only_the_downhill_view() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let map = CollisionMap::load(Path::new(&root)).unwrap();
    let upper = [420., 5532., 756.4];
    let lower = [420., 5520., 749.4];
    let eye = [upper[0], upper[1], upper[2] + 0.65];
    let raised = [upper[0], upper[1], upper[2] + 2.1];
    let uphill = [lower[0], lower[1], lower[2] + 1.2];
    assert!(map.clear_segment(eye, raised));
    assert!(!map.visible_from(eye, lower));
    assert!(map.visible_from(raised, lower));
    assert!(!map.visible_from(uphill, upper));
    assert!(!map.visible_from(eye, lower));
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn passing_a_corner_keeps_the_exposed_end_of_the_car_in_view() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let map = CollisionMap::load(Path::new(&root)).unwrap();
    let observer = [195., -949., 31.];
    let eye = [195., -949., 32.2];
    let covered = [207., -957., 31.];
    let corner = [207., -954.5, 31.];
    let open = [207., -951., 31.];
    assert!(!map.target_visible(eye, covered, Some(0.)));
    assert!(!map.visible_from(eye, corner));
    assert!(map.target_visible(eye, corner, Some(0.)));
    assert!(!map.target_visible(eye, corner, Some(90.)));
    assert!(map.target_visible(eye, corner, Some(0.)));
    assert!(!map.visible_from([207., -954.5, 32.2], observer));
    assert!(map.visible_from(eye, open));
    assert!(map.visible_from([207., -951., 32.2], observer));
    for step in 0..=35 {
        let car = [207., -954.5 + step as f32 * 0.1, 31.];
        assert!(map.target_visible(eye, car, Some(0.)), "{car:?}");
    }
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn visibility_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let start = Instant::now();
    let mut map = CollisionMap::load(Path::new(&root)).unwrap();
    println!("FOG_LOAD ms={}", start.elapsed().as_millis());
    for (a, b, visible) in [
        ([195., -934., 31.], [203., -934., 31.], true),
        ([301., -980., 36.8], [308., -980., 36.8], false),
        ([306., -961., 36.8], [306., -966., 36.8], true),
    ] {
        assert_eq!(map.visible(a, b), visible);
        assert_eq!(map.visible(b, a), visible);
    }
    let scenes = |map: &CollisionMap, suffix: &str| {
        for (name, sites, width, spacing, moving) in [
            ("plaza", &SITES[..1], 8, 3., false),
            ("city", &SITES[1..2], 8, 6., true),
            ("dispersed", &SITES, 4, 8., true),
            ("long", &SITES[..2], 5, 65., true),
        ] {
            measure(
                map,
                &format!("{name}{suffix}"),
                sites,
                width,
                spacing,
                moving,
            );
        }
    };
    scenes(&map, "");
    let start = Instant::now();
    let layers = MapCollision::default()
        .update(Path::new(&root), &[])
        .unwrap();
    println!("FOG_PROPS ms={}", start.elapsed().as_millis());
    map.set_layers(layers);
    scenes(&map, "+props");
}

const TICK: u64 = 20;
const TICKS: u64 = 750;
const SEND_TICKS: u64 = 3;

struct Walker {
    position: [f32; 3],
    heading: f32,
    speed: f32,
}

fn next_random(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state >> 8) as f32 / 16_777_216.
}

fn walk(map: &CollisionMap, walker: &mut Walker, random: &mut u32) {
    if next_random(random) < 0.01 {
        walker.heading += (next_random(random) - 0.5) * 3.;
    }
    for _ in 0..8 {
        let step = walker.speed * TICK as f32 / 1000.;
        let (sin, cos) = walker.heading.sin_cos();
        let [x, y, z] = walker.position;
        let next = [x + cos * step, y + sin * step, z];
        let ahead = [x + cos * (step + 0.5), y + sin * (step + 0.5), z];
        if map.clear_segment(walker.position, ahead) {
            walker.position = next;
            return;
        }
        walker.heading += 0.9 + next_random(random);
    }
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn walking_players_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let truth = CollisionMap::load(Path::new(&root)).unwrap();
    for (name, count, sites, speed) in [
        ("sprint32", 32_u16, &SITES[..2], 7.),
        ("sprint128", 128, &SITES[..], 7.),
        ("standing128", 128, &SITES[..], 0.),
    ] {
        let (mut sync, _world) = big_world(count);
        sync.settings.fog_of_war = true;
        sync.collision = Some(CollisionMap::load(Path::new(&root)).unwrap());
        let mut random = 0x1234_5678;
        let mut walkers: Vec<_> = (0..count)
            .map(|id| {
                let [x, y, z] = sites[usize::from(id) % sites.len()];
                let spread = |random: &mut u32| (next_random(random) - 0.5) * 60.;
                Walker {
                    position: [x + spread(&mut random), y + spread(&mut random), z],
                    heading: next_random(&mut random) * std::f32::consts::TAU,
                    speed,
                }
            })
            .collect();
        let pairs = usize::from(count) * usize::from(count);
        let mut seen = vec![false; pairs];
        let mut sent = vec![None; pairs];
        let (mut leads, mut dropped, mut flickers) = (Vec::new(), 0, 0);
        let (mut extra, mut hidden) = (0_u64, 0_u64);
        let mut ended: Vec<Option<u64>> = vec![None; pairs];
        let mut elapsed = Vec::new();
        let mut followed = Vec::new();
        for tick in 1..=TICKS {
            let now = 1_000_000 + tick * TICK;
            for (id, walker) in (1..).zip(&mut walkers) {
                walk(&truth, walker, &mut random);
                if (tick + u64::from(id)).is_multiple_of(SEND_TICKS) {
                    sync.handle_clones(id, vec![position_at(id, walker.position)], |_| true, now);
                }
            }
            let order: Vec<_> = (1..=count).collect();
            let start = Instant::now();
            sync.follow_players(now);
            followed.push(start.elapsed().as_nanos());
            let start = Instant::now();
            let index = sync.spatial_index();
            let occupied = sync.occupied_vehicles();
            sync.frames_for_tick(&order, now, None, &occupied, index.as_ref(), 1, None);
            elapsed.push(start.elapsed().as_micros());
            for observer in 1..=count {
                let [x, y, z] = walkers[usize::from(observer) - 1].position;
                for target in (1..=count).filter(|&target| target != observer) {
                    let pair =
                        usize::from(observer - 1) * usize::from(count) + usize::from(target - 1);
                    let known = sync.players[&observer].visible.contains_key(&target);
                    let position = walkers[usize::from(target) - 1].position;
                    let near = (0..2)
                        .map(|i| (position[i] - [x, y][i]).powi(2))
                        .sum::<f32>();
                    if near > 100_f32.powi(2) {
                        continue;
                    }
                    let clear = truth.target_visible([x, y, z + 0.65], position, None);
                    if known && sent[pair].is_none() {
                        sent[pair] = Some(now);
                        flickers += usize::from(ended[pair].is_some_and(|end| now - end < 1000));
                    } else if !known && sent[pair].take().is_some() {
                        ended[pair] = Some(now);
                    }
                    if tick > 50 {
                        if clear && !seen[pair] {
                            leads.push(sent[pair].map_or(0, |sent| now - sent));
                        }
                        dropped += u64::from(clear && !known);
                        hidden += u64::from(!clear);
                        extra += u64::from(!clear && known);
                    }
                    seen[pair] = clear;
                }
            }
        }
        elapsed.sort_unstable();
        followed.sort_unstable();
        let late = |limit| leads.iter().filter(|&&lead| lead < limit).count();
        println!(
            "FOG_WALK {name} median_us={} p95_us={} max_us={} appearances={} under_100ms={} under_200ms={} missing_ticks={dropped} flickers={flickers} shown_behind_cover={:.1}% follow_median_ns={}",
            elapsed[elapsed.len() / 2],
            elapsed[elapsed.len() * 95 / 100],
            elapsed[elapsed.len() - 1],
            leads.len(),
            late(100),
            late(200),
            extra as f64 * 100. / hidden.max(1) as f64,
            followed[followed.len() / 2],
        );
    }
}

const PAIRS: u16 = 32;
const ROUNDS: usize = 10;
const WIRE: u64 = 40;
const PAUSE: u64 = 500;
const WARMUP: u64 = 3000;

struct Peek {
    stander: [f32; 3],
    from: [f32; 3],
    to: [f32; 3],
    start: u64,
}

impl Peek {
    fn find(map: &CollisionMap, lengths: [f32; 2], observer_peeks: bool, random: &mut u32) -> Self {
        loop {
            let [x, y, z] = SITES[(next_random(random) * SITES.len() as f32) as usize];
            let mut spot = || {
                let dx = (next_random(random) - 0.5) * 60.;
                [x + dx, y + (next_random(random) - 0.5) * 60., z]
            };
            let (stander, from) = (spot(), spot());
            let angle = next_random(random) * std::f32::consts::TAU;
            let length = lengths[0] + next_random(random) * (lengths[1] - lengths[0]);
            let (sin, cos) = angle.sin_cos();
            let along = |distance: f32| [from[0] + cos * distance, from[1] + sin * distance, z];
            let to = along(length);
            let visible = |mover: [f32; 3]| {
                let (observer, target) = if observer_peeks {
                    (mover, stander)
                } else {
                    (stander, mover)
                };
                map.target_visible(eye(observer), target, None)
            };
            let near = (from[0] - stander[0]).hypot(from[1] - stander[1]);
            if (5. ..=60.).contains(&near)
                && [stander, from, to]
                    .iter()
                    .all(|&[x, y, z]| !map.clear_segment([x, y, z], [x, y, z - 4.]))
                && !visible(from)
                && visible(to)
                && map.clear_segment(from, along(length + 0.5))
            {
                let start = WARMUP + (next_random(random) * 200.) as u64;
                return Self {
                    stander,
                    from,
                    to,
                    start,
                };
            }
        }
    }

    fn length(&self) -> f32 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }

    fn travel(&self, speed: f32, ramp: f32) -> u64 {
        let length = self.length();
        let seconds = if length < speed * ramp * 0.5 {
            (2. * length * ramp / speed).sqrt()
        } else {
            length / speed + ramp * 0.5
        };
        (seconds * 1000.) as u64
    }

    fn mover(&self, time: u64, speed: f32, ramp: f32) -> [f32; 3] {
        let travel = self.travel(speed, ramp);
        let back = self.start + travel + PAUSE;
        let moving = if time < back {
            time.saturating_sub(self.start)
        } else {
            (time - back).min(travel)
        };
        let seconds = moving as f32 / 1000.;
        let distance = if seconds < ramp {
            speed * seconds * seconds / (2. * ramp)
        } else {
            speed * (seconds - ramp * 0.5)
        };
        let share = (distance / self.length()).min(1.);
        let share = if time < back { share } else { 1. - share };
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * share)
    }
}

fn eye([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, z + 0.65]
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn peeking_players_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let truth = CollisionMap::load(Path::new(&root)).unwrap();
    let mut map = Some(CollisionMap::load(Path::new(&root)).unwrap());
    for (name, observer_peeks, driving, speed, ramp, lengths) in [
        ("target_sprint", false, false, 7., 0.2, [1., 8.]),
        ("observer_sprint", true, false, 7., 0.2, [1., 8.]),
        ("target_car", false, true, 20., 1., [5., 25.]),
    ] {
        let mut random = 0x1234_5678;
        let (mut leads, mut elapsed) = (Vec::new(), Vec::new());
        let (mut leaked, mut hidden) = (0_u64, 0_u64);
        let (mut presented, mut never) = (0, 0);
        for _ in 0..ROUNDS {
            let peeks: Vec<_> = (0..PAIRS)
                .map(|_| Peek::find(&truth, lengths, observer_peeks, &mut random))
                .collect();
            let (mut sync, world) = big_world(PAIRS * 2);
            sync.settings.fog_of_war = true;
            let mut loaded = map.take().unwrap();
            loaded.clear_cache();
            sync.collision = Some(loaded);
            for pair in 0..PAIRS {
                sync.report_latency(pair * 2 + 1, 80);
                sync.report_latency(pair * 2 + 2, 80);
                if driving {
                    let (driver, car) = (pair * 2 + 2, 1000 + pair);
                    sync.handle(
                        driver,
                        ClientPacket::Clones(vec![automobile(car, 0x1234, 5, 0)]),
                        |_| true,
                    )
                    .unwrap();
                    let handle = world.entity_for_object(car).unwrap().handle;
                    assert!(world.resolve_creation(handle, true));
                    set_position(
                        &mut sync.entities.get_mut(&car).unwrap().tree,
                        16,
                        17,
                        512,
                        false,
                    );
                    sit(&mut sync, driver, usize::from(car), 0);
                }
            }
            let order: Vec<_> = (1..=PAIRS * 2).collect();
            let end = peeks
                .iter()
                .map(|peek| peek.start + peek.travel(speed, ramp) * 2 + PAUSE)
                .max()
                .unwrap();
            let mut since = vec![None; peeks.len()];
            let mut shown: Vec<Option<u64>> = vec![None; peeks.len()];
            let mut lead: Vec<Option<i64>> = vec![None; peeks.len()];
            for tick in 1..=end / TICK {
                let time = tick * TICK;
                let now = 1_000_000 + time;
                for (pair, peek) in (0..).zip(&peeks) {
                    for (id, moves) in [
                        (pair * 2 + 1, observer_peeks),
                        (pair * 2 + 2, !observer_peeks),
                    ] {
                        if !(tick + u64::from(id)).is_multiple_of(SEND_TICKS) {
                            continue;
                        }
                        let position = if moves {
                            peek.mover(time.saturating_sub(WIRE), speed, ramp)
                        } else {
                            peek.stander
                        };
                        let clone = if driving && moves {
                            car_at(1000 + pair, position)
                        } else {
                            position_at(id, position)
                        };
                        sync.handle_clones(id, vec![clone], |_| true, now);
                    }
                }
                let start = Instant::now();
                sync.follow_players(now);
                let index = sync.spatial_index();
                let occupied = sync.occupied_vehicles();
                sync.frames_for_tick(&order, now, None, &occupied, index.as_ref(), 1, None);
                elapsed.push(start.elapsed().as_micros());
                for (i, (pair, peek)) in (0..).zip(&peeks).enumerate() {
                    let (stander, mover) = (pair * 2 + 1, pair * 2 + 2);
                    let (stander, mover) = if observer_peeks {
                        (mover, stander)
                    } else {
                        (stander, mover)
                    };
                    let (observer, target) = if observer_peeks {
                        (mover, stander)
                    } else {
                        (stander, mover)
                    };
                    let known = sync.players[&observer].visible.contains_key(&target);
                    since[i] = known.then(|| since[i].unwrap_or(time));
                    let position = peek.mover(time, speed, ramp);
                    let (from, to) = if observer_peeks {
                        (position, peek.stander)
                    } else {
                        (peek.stander, position)
                    };
                    let clear = truth.target_visible(eye(from), to, None);
                    if (peek.start - 1000..peek.start).contains(&time) && !clear {
                        hidden += 1;
                        leaked += u64::from(known);
                    }
                    if lead[i].is_some() || time < peek.start {
                        continue;
                    }
                    if let Some(shown) = shown[i] {
                        if known {
                            lead[i] = Some(shown as i64 - time as i64);
                        }
                    } else if clear {
                        shown[i] = Some(time);
                        if let Some(since) = since[i] {
                            presented += usize::from(since < peek.start);
                            lead[i] = Some((time - since.max(peek.start)) as i64);
                        }
                    }
                }
            }
            for (lead, shown) in lead.into_iter().zip(shown) {
                let shown = shown.expect("the peek never became visible");
                never += usize::from(lead.is_none());
                leads.push(lead.unwrap_or(shown as i64 - end as i64));
            }
            map = sync.collision.take();
        }
        leads.sort_unstable();
        elapsed.sort_unstable();
        let under = |limit| leads.iter().filter(|&&lead| lead < limit).count();
        println!(
            "FOG_PEEK {name} peeks={} late={} under_100ms={} under_200ms={} median_lead_ms={} p10_lead_ms={} sent_before_move={presented} never_sent={never} leak={:.1}% median_us={} p95_us={}",
            leads.len(),
            under(0),
            under(100),
            under(200),
            leads[leads.len() / 2],
            leads[leads.len() / 10],
            leaked as f64 * 100. / hidden.max(1) as f64,
            elapsed[elapsed.len() / 2],
            elapsed[elapsed.len() * 95 / 100],
        );
    }
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn returning_players_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let truth = CollisionMap::load(Path::new(&root)).unwrap();
    let (speed, ramp) = (7., 0.2);
    let mut random = 0x1234_5678;
    let mut leads: Vec<i64> = Vec::new();
    for _ in 0..ROUNDS {
        let peeks: Vec<_> = (0..PAIRS)
            .map(|_| Peek::find(&truth, [1., 8.], false, &mut random))
            .collect();
        let (mut sync, _world) = big_world(PAIRS * 2);
        sync.settings.fog_of_war = true;
        sync.collision = Some(CollisionMap::load(Path::new(&root)).unwrap());
        for id in 1..=PAIRS * 2 {
            sync.report_latency(id, 80);
        }
        let order: Vec<_> = (1..=PAIRS * 2).collect();
        let mut pending = vec![None; peeks.len()];
        let mut known_since = vec![None; peeks.len()];
        let mut hidden = vec![true; peeks.len()];
        for tick in 1..=12_000 / TICK {
            let time = tick * TICK;
            let now = 1_000_000 + time;
            let place = |pair: usize, time: u64| {
                let peek: &Peek = &peeks[pair];
                let rest = 100 + pair as u64 * 40;
                let cycle = peek.travel(speed, ramp) * 2 + PAUSE + rest;
                let moved = time.saturating_sub(peek.start);
                peek.mover(peek.start + moved % cycle, speed, ramp)
            };
            for (pair, peek) in (0..).zip(&peeks) {
                for (id, position) in [
                    (pair * 2 + 1, peek.stander),
                    (
                        pair * 2 + 2,
                        place(usize::from(pair), time.saturating_sub(WIRE)),
                    ),
                ] {
                    if (tick + u64::from(id)).is_multiple_of(SEND_TICKS) {
                        sync.handle_clones(id, vec![position_at(id, position)], |_| true, now);
                    }
                }
            }
            sync.follow_players(now);
            let index = sync.spatial_index();
            let occupied = sync.occupied_vehicles();
            sync.frames_for_tick(&order, now, None, &occupied, index.as_ref(), 1, None);
            for (i, (pair, peek)) in (0..).zip(&peeks).enumerate() {
                let known = sync.players[&(pair * 2 + 1)]
                    .visible
                    .contains_key(&(pair * 2 + 2));
                known_since[i] = known.then(|| known_since[i].unwrap_or(time));
                let clear = truth.target_visible(eye(peek.stander), place(i, time), None);
                let first = time < peek.start + peek.travel(speed, ramp) + PAUSE;
                if clear && hidden[i] && !first {
                    pending[i] = Some(time);
                }
                hidden[i] = !clear;
                if let (Some(shown), Some(since)) = (pending[i], known_since[i]) {
                    leads.push(shown as i64 - since as i64);
                    pending[i] = None;
                }
            }
        }
        leads.extend(
            pending
                .into_iter()
                .flatten()
                .map(|shown| shown as i64 - 12_000),
        );
    }
    leads.sort_unstable();
    let under = |limit| leads.iter().filter(|&&lead| lead < limit).count();
    println!(
        "FOG_RETURN appearances={} late={} over_100ms_late={} over_200ms_late={} worst_ms={} median_lead_ms={}",
        leads.len(),
        under(0),
        under(-100),
        under(-200),
        leads[0],
        leads[leads.len() / 2],
    );
}

const TURN: f32 = 3.5;
const REACH: f32 = 3.5;

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn turning_camera_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let truth = CollisionMap::load(Path::new(&root)).unwrap();
    let mut random = 0x1234_5678;
    let mut leads: Vec<i64> = Vec::new();
    let offset = |angle: f32| [REACH * angle.cos(), REACH * angle.sin(), 1.0_f32];
    let camera = |[x, y, z]: [f32; 3], angle: f32| {
        let [dx, dy, dz] = offset(angle);
        [x + dx, y + dy, z + dz]
    };
    for _ in 0..ROUNDS {
        let mut scenes = Vec::new();
        while scenes.len() < usize::from(PAIRS) {
            let [x, y, z] = SITES[(next_random(&mut random) * SITES.len() as f32) as usize];
            let mut spot = || {
                let dx = (next_random(&mut random) - 0.5) * 60.;
                [x + dx, y + (next_random(&mut random) - 0.5) * 60., z]
            };
            let (observer, target) = (spot(), spot());
            let start = next_random(&mut random) * std::f32::consts::TAU;
            let sees = |angle: f32| {
                let camera = camera(observer, angle);
                truth.clear_segment(eye(observer), camera)
                    && truth.target_visible(camera, target, None)
            };
            if [observer, target]
                .iter()
                .all(|&[x, y, z]| !truth.clear_segment([x, y, z], [x, y, z - 4.]))
                && (observer[0] - target[0]).hypot(observer[1] - target[1]) > 5.
                && !truth.player_visible(eye(observer), eye(observer), target, true)
                && (0..=4).all(|step| !sees(start + step as f32 * 0.07))
                && (5..30).any(|step| sees(start + step as f32 * 0.07))
            {
                scenes.push((observer, target, start));
            }
        }
        let (mut sync, _world) = big_world(PAIRS * 2);
        sync.settings.fog_of_war = true;
        sync.collision = Some(CollisionMap::load(Path::new(&root)).unwrap());
        for id in 1..=PAIRS * 2 {
            sync.report_latency(id, 80);
        }
        let order: Vec<_> = (1..=PAIRS * 2).collect();
        let mut known_since = vec![None; scenes.len()];
        let mut shown = vec![None; scenes.len()];
        let mut done = vec![false; scenes.len()];
        for tick in 1..=4000 / TICK {
            let time = tick * TICK;
            let now = 1_000_000 + time;
            for (pair, &(observer, target, start)) in (0..).zip(&scenes) {
                let turned =
                    |time: u64| start + time.saturating_sub(WARMUP / 2) as f32 / 1000. * TURN;
                for (id, position) in [(pair * 2 + 1, observer), (pair * 2 + 2, target)] {
                    if (tick + u64::from(id)).is_multiple_of(SEND_TICKS) {
                        sync.handle_clones(id, vec![position_at(id, position)], |_| true, now);
                    }
                }
                if (tick + u64::from(pair)).is_multiple_of(3) {
                    let angle = turned(time.saturating_sub(WIRE));
                    sync.report_camera(pair * 2 + 1, &super::camera_payload(-1, offset(angle)));
                }
            }
            sync.follow_players(now);
            let index = sync.spatial_index();
            let occupied = sync.occupied_vehicles();
            sync.frames_for_tick(&order, now, None, &occupied, index.as_ref(), 1, None);
            for (i, (pair, &(observer, target, start))) in (0..).zip(&scenes).enumerate() {
                let known = sync.players[&(pair * 2 + 1)]
                    .visible
                    .contains_key(&(pair * 2 + 2));
                known_since[i] = known.then(|| known_since[i].unwrap_or(time));
                let angle = start + time.saturating_sub(WARMUP / 2) as f32 / 1000. * TURN;
                let from = camera(observer, angle);
                let clear = truth.clear_segment(eye(observer), from)
                    && truth.target_visible(from, target, None);
                if clear && shown[i].is_none() && !done[i] {
                    shown[i] = Some(time);
                }
                if let (Some(at), Some(since)) = (shown[i], known_since[i])
                    && !done[i]
                {
                    leads.push(at as i64 - since as i64);
                    done[i] = true;
                }
            }
        }
        leads.extend(
            shown
                .into_iter()
                .zip(done)
                .filter_map(|(at, done)| at.filter(|_| !done))
                .map(|at| at as i64 - 4000),
        );
    }
    leads.sort_unstable();
    let under = |limit| leads.iter().filter(|&&lead| lead < limit).count();
    println!(
        "FOG_TURN appearances={} late={} under_100ms={} over_100ms_late={} worst_ms={} median_lead_ms={}",
        leads.len(),
        under(0),
        under(100),
        under(-100),
        leads[0],
        leads[leads.len() / 2],
    );
}
