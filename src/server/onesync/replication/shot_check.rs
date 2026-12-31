use std::{
    collections::VecDeque,
    iter,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{Recipient, Replication, ScriptWorld, collision::MapView};

type Point = [f32; 3];

const STEP_MILLIS: u64 = 100;
const MAX_GAP_MILLIS: u64 = 300;
const MAX_STEPS: usize = 16;
const INTERPOLATION_MILLIS: u64 = 300;
const MAX_LOOKBACK_MILLIS: u64 = 1000;
const MAX_SPEED: f32 = 15.0;
const JITTER_METERS: f32 = 1.0;
const CHECKS_PER_SECOND: u8 = 4;
const WORK_PER_SECOND: Duration = Duration::from_millis(if cfg!(test) { 10_000 } else { 20 });
const ANNOUNCE_MILLIS: u64 = 10_000;
const EYE: f32 = 0.65;
const LEAN: f32 = 0.8;
const BODY_SIDE: f32 = 0.5;

#[derive(Default)]
pub(super) struct ShotWork {
    second: u64,
    spent: Duration,
}

impl ShotWork {
    fn allows(&mut self, now: u64) -> bool {
        if self.second != now / 1000 {
            *self = Self {
                second: now / 1000,
                spent: Duration::ZERO,
            };
        }
        self.spent < WORK_PER_SECOND
    }
}

struct Step {
    at: u64,
    position: Point,
}

#[derive(Default)]
pub(super) struct ShotRecord {
    steps: VecDeque<Step>,
    bucket: i32,
    second: u64,
    checks: u8,
    count: u32,
    announced: Option<u64>,
}

pub(in crate::server) struct ShotThroughWall {
    pub(in crate::server) shooter: u16,
    pub(in crate::server) victim: u16,
    pub(in crate::server) weapon: u32,
    pub(in crate::server) distance: f64,
    pub(in crate::server) count: u32,
    pub(in crate::server) announce: bool,
}

impl ShotThroughWall {
    pub(in crate::server) fn arguments(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct Details {
            weapon: u32,
            distance: f64,
            count: u32,
        }
        let details = Details {
            weapon: self.weapon,
            distance: self.distance,
            count: self.count,
        };
        rmp_serde::to_vec_named(&(self.shooter.to_string(), self.victim.to_string(), details))
            .expect("serializable shot report")
    }
}

impl ShotRecord {
    pub(super) fn forget_positions(&mut self) {
        self.steps = VecDeque::new();
    }

    fn follow(&mut self, position: Option<Point>, bucket: i32, now: u64) {
        let Some(position) = position.filter(|_| self.bucket == bucket) else {
            self.bucket = bucket;
            self.steps.clear();
            return;
        };
        if let Some(last) = self.steps.back() {
            if now.saturating_sub(last.at) < STEP_MILLIS {
                return;
            }
            if !last.leads_to(position, now) {
                self.steps.clear();
            }
        }
        if self.steps.len() == MAX_STEPS {
            self.steps.pop_front();
        }
        self.steps.push_back(Step { at: now, position });
    }

    fn places(&self, position: Point, now: u64, lookback: u64) -> Option<Vec<Point>> {
        if !self.steps.back()?.leads_to(position, now) {
            return None;
        }
        let start = now.checked_sub(lookback)?;
        let first = self.steps.iter().rposition(|step| step.at <= start)?;
        let mut places = vec![position];
        for step in self.steps.range(first..).rev() {
            if places.last() != Some(&step.position) {
                places.push(step.position);
            }
        }
        Some(places)
    }

    fn may_check(&mut self, now: u64) -> bool {
        if self.second != now / 1000 {
            self.second = now / 1000;
            self.checks = 0;
        }
        self.checks += u8::from(self.checks <= CHECKS_PER_SECOND);
        self.checks <= CHECKS_PER_SECOND
    }

    fn count_hit(&mut self, now: u64) -> bool {
        self.count = self.count.saturating_add(1);
        let announce = self
            .announced
            .is_none_or(|last| now.saturating_sub(last) >= ANNOUNCE_MILLIS);
        if announce {
            self.announced = Some(now);
        }
        announce
    }
}

impl Step {
    fn leads_to(&self, position: Point, now: u64) -> bool {
        let elapsed = now.saturating_sub(self.at);
        let reach = MAX_SPEED * elapsed as f32 / 1000.0 + JITTER_METERS;
        elapsed <= MAX_GAP_MILLIS && distance(self.position, position) <= reach
    }
}

impl Replication {
    pub(super) fn follow_shooters(&mut self, now: u64) {
        let world = self.script_world.as_ref().map(ScriptWorld::shared);
        let places: Vec<_> = self
            .players
            .keys()
            .map(|&id| {
                let bucket = world.as_ref().and_then(|world| world.player_bucket(id));
                (self.position_on_foot(id), bucket.unwrap_or_default())
            })
            .collect();
        for (player, (position, bucket)) in self.players.values_mut().zip(places) {
            player.shots.follow(position, bucket, now);
        }
    }

    fn position_on_foot(&self, player: u16) -> Option<Point> {
        let ped = self.entities.get(&self.players.get(&player)?.entity_id?)?;
        if ped.tree.player_vehicle().is_some() {
            return None;
        }
        ped.position_3d()
    }

    pub(in crate::server::onesync) fn shot_through_wall(
        &mut self,
        shooter: u16,
        victim: u16,
        weapon: u32,
        now: u64,
    ) -> Option<ShotThroughWall> {
        if !self.settings.shot_check
            || !self.shot_work.allows(now)
            || !self.players.get_mut(&shooter)?.shots.may_check(now)
        {
            return None;
        }
        let started = Instant::now();
        let blocked = self.wall_covers(shooter, victim, now);
        self.shot_work.spent += started.elapsed();
        let distance = blocked?;
        let shots = &mut self.players.get_mut(&shooter)?.shots;
        let announce = shots.count_hit(now);
        Some(ShotThroughWall {
            shooter,
            victim,
            weapon,
            distance: (f64::from(distance) * 10.0).round() / 10.0,
            count: shots.count,
            announce,
        })
    }

    fn wall_covers(&self, shooter: u16, victim: u16, now: u64) -> Option<f32> {
        let shooter_lookback = self.players[&shooter].latency + INTERPOLATION_MILLIS;
        let lookback = shooter_lookback + self.players.get(&victim)?.latency;
        if lookback > MAX_LOOKBACK_MILLIS {
            return None;
        }
        let from = self.position_on_foot(shooter)?;
        let to = self.position_on_foot(victim)?;
        let origins = self.players[&shooter]
            .shots
            .places(from, now, shooter_lookback)?;
        let targets = self.players[&victim].shots.places(to, now, lookback)?;
        let map = self.collision.as_ref()?.view();
        let world = self.script_world.as_ref().map(ScriptWorld::shared);
        let cameras = camera_offsets(&self.recipient(shooter, world.as_deref(), now), map);
        drop(world);
        let blocked = targets.iter().all(|&target| {
            origins.iter().all(|&origin| {
                muzzles(origin, target, &cameras).all(|muzzle| {
                    body_points(target, origin)
                        .into_iter()
                        .all(|point| map.solid_wall_between(muzzle, point))
                })
            })
        });
        blocked.then(|| distance(from, to))
    }
}

fn camera_offsets(shooter: &Recipient, map: MapView) -> Vec<Point> {
    let Some(focus) = shooter.focus else {
        return Vec::new();
    };
    shooter
        .fog_cameras
        .into_iter()
        .flatten()
        .filter(|&camera| map.clear_segment(raised(focus, EYE), camera))
        .map(|camera| std::array::from_fn(|axis| camera[axis] - focus[axis]))
        .collect()
}

fn muzzles(origin: Point, target: Point, cameras: &[Point]) -> impl Iterator<Item = Point> {
    let cameras = cameras
        .iter()
        .map(move |offset| std::array::from_fn(|axis| origin[axis] + offset[axis]));
    [
        raised(origin, EYE),
        beside(origin, target, LEAN, 0.5),
        beside(origin, target, -LEAN, 0.5),
        raised(origin, 1.0),
    ]
    .into_iter()
    .chain(cameras)
}

fn body_points(body: Point, seen_from: Point) -> [Point; 6] {
    [
        raised(body, 0.4),
        raised(body, 0.75),
        body,
        raised(body, -0.75),
        beside(body, seen_from, BODY_SIDE, 0.4),
        beside(body, seen_from, -BODY_SIDE, 0.4),
    ]
}

fn raised([x, y, z]: Point, height: f32) -> Point {
    [x, y, z + height]
}

fn beside([x, y, z]: Point, toward: Point, side: f32, height: f32) -> Point {
    let [dx, dy] = [toward[0] - x, toward[1] - y];
    let scale = side / dx.hypot(dy).max(0.01);
    [x + dy * scale, y - dx * scale, z + height]
}

fn distance(from: Point, to: Point) -> f32 {
    iter::zip(from, to)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>()
        .sqrt()
}

#[cfg(test)]
#[test]
fn all_checks_together_stop_at_the_time_limit_until_the_next_second() {
    let mut work = ShotWork::default();
    assert!(work.allows(5000));
    work.spent += WORK_PER_SECOND;
    assert!(!work.allows(5999));
    assert!(work.allows(6000));
}
