use std::f32::consts::{FRAC_PI_2, PI, TAU};

const TURN_LEAD_MILLIS: u64 = 250;
const TURN_STALE_MILLIS: u64 = 120;
const MIN_TURN: f32 = 0.3;
const MAX_TURN: f32 = FRAC_PI_2;
const SAMPLE_MILLIS: u64 = 100;
const STALE_MILLIS: u64 = 400;
const REACTION_MILLIS: u64 = 350;
const MAX_LEAD_MILLIS: u64 = 600;
const START_MILLIS: u64 = 300;
const MIN_SPAN_MILLIS: u64 = 40;
const RECHECK_MILLIS: u64 = 150;
const HOLD_MILLIS: u64 = 600;
const MIN_SPEED: f32 = 0.5;
const MAX_SPEED: f32 = 150.0;
const SPRINT_SPEED: f32 = 7.0;
const RUN_SPEED: f32 = 12.0;
const DRIVE_SPEED: f32 = 75.0;
const SETTLE_MILLIS: u64 = 350;
const MAX_STRIDE_MILLIS: u64 = 500;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    position: [f32; 3],
    velocity: [f32; 3],
    sampled: u64,
    started: u64,
    lead: u64,
    start_speed: f32,
    top_speed: f32,
}

impl Motion {
    pub(super) fn new(position: [f32; 3], now: u64, driving: bool) -> Self {
        let (start_speed, top_speed) = if driving {
            (0.0, DRIVE_SPEED)
        } else {
            (SPRINT_SPEED, RUN_SPEED)
        };
        Self {
            position,
            velocity: [0.0; 3],
            sampled: now,
            started: 0,
            lead: REACTION_MILLIS,
            start_speed,
            top_speed,
        }
    }

    pub(super) fn track(&mut self, position: [f32; 3], now: u64, latency: u64) {
        let mut elapsed = now.saturating_sub(self.sampled);
        let resting = self.velocity == [0.0; 3] || elapsed > STALE_MILLIS;
        if resting && position != self.position {
            elapsed = elapsed.clamp(MIN_SPAN_MILLIS, SAMPLE_MILLIS);
            self.started = now;
        } else if !resting && elapsed < SAMPLE_MILLIS {
            return;
        }
        let reachable = within_reach(self.position, position, elapsed);
        self.velocity = std::array::from_fn(|axis| {
            if reachable {
                (position[axis] - self.position[axis]) * 1000.0 / elapsed.max(1) as f32
            } else {
                0.0
            }
        });
        self.position = position;
        self.sampled = now;
        self.lead = (REACTION_MILLIS + latency).min(MAX_LEAD_MILLIS);
    }

    pub(super) fn speed(&self) -> f32 {
        length_squared(self.velocity).sqrt()
    }

    pub(super) fn offset(&self, now: u64) -> Option<[f32; 3]> {
        let speed = length_squared(self.velocity).sqrt();
        let slowest = if now.saturating_sub(self.started) < START_MILLIS {
            self.start_speed
        } else {
            0.0
        };
        let expected = speed.max(slowest).min(self.top_speed);
        let seconds = self.lead as f32 / 1000.0 * expected / speed;
        (speed >= MIN_SPEED && now.saturating_sub(self.sampled) <= STALE_MILLIS)
            .then(|| self.velocity.map(|speed| speed * seconds))
    }
}

pub(super) struct Turn {
    heading: f32,
    speed: f32,
    sampled: u64,
}

impl Turn {
    pub(super) fn track(turn: &mut Option<Self>, [x, y, _]: [f32; 3], now: u64) {
        let heading = y.atan2(x);
        let Some(previous) = turn else {
            *turn = Some(Self {
                heading,
                speed: 0.0,
                sampled: now,
            });
            return;
        };
        let elapsed = now.saturating_sub(previous.sampled);
        if heading == previous.heading && elapsed < TURN_STALE_MILLIS || elapsed < MIN_SPAN_MILLIS {
            return;
        }
        let turned = (heading - previous.heading + PI).rem_euclid(TAU) - PI;
        previous.speed = turned * 1000.0 / elapsed.min(SAMPLE_MILLIS) as f32;
        previous.heading = heading;
        previous.sampled = now;
    }

    pub(super) fn ahead(&self, [x, y, z]: [f32; 3], latency: u64, now: u64) -> Option<[f32; 3]> {
        if self.speed.abs() < MIN_TURN || now.saturating_sub(self.sampled) > TURN_STALE_MILLIS {
            return None;
        }
        let seconds = (TURN_LEAD_MILLIS + latency).min(MAX_LEAD_MILLIS) as f32 / 1000.0;
        let (sin, cos) = (self.speed * seconds).clamp(-MAX_TURN, MAX_TURN).sin_cos();
        Some([x * cos - y * sin, x * sin + y * cos, z])
    }
}

struct Stride {
    speed: f32,
    unchecked: f32,
}

const WALKING: Stride = Stride {
    speed: 40.0,
    unchecked: 3.0,
};
const DRIVING: Stride = Stride {
    speed: MAX_SPEED,
    unchecked: 10.0,
};

pub(super) struct Footing {
    position: [f32; 3],
    moved: u64,
    settles: u64,
}

impl Footing {
    pub(super) fn new(position: [f32; 3], now: u64) -> Self {
        Self {
            position,
            moved: now,
            settles: 0,
        }
    }

    pub(super) fn settled(&self, now: u64) -> bool {
        now >= self.settles
    }

    pub(super) fn step(
        &mut self,
        position: [f32; 3],
        now: u64,
        driving: bool,
        open: impl FnOnce([f32; 3], [f32; 3]) -> bool,
    ) {
        let stride = if driving { DRIVING } else { WALKING };
        let elapsed = now.saturating_sub(self.moved);
        let [x, y, _] = std::array::from_fn(|axis| position[axis] - self.position[axis]);
        let distance = x.hypot(y);
        let reach = stride.speed * elapsed.clamp(SAMPLE_MILLIS, MAX_STRIDE_MILLIS) as f32 / 1000.0;
        if distance > reach || distance > stride.unchecked && !open(self.position, position) {
            *self = Self::new(position, now);
            self.settles = now + SETTLE_MILLIS;
        } else if elapsed >= SAMPLE_MILLIS && position != self.position {
            self.position = position;
            self.moved = now;
        }
    }
}

pub(super) struct Sighting {
    position: [f32; 3],
    seen: u32,
}

impl Sighting {
    pub(super) fn new(position: [f32; 3], now: u64) -> Self {
        Self {
            position,
            seen: now as u32,
        }
    }

    pub(super) fn stays(
        &mut self,
        position: [f32; 3],
        now: u64,
        in_sight: impl FnOnce() -> bool,
    ) -> bool {
        let elapsed = u64::from((now as u32).wrapping_sub(self.seen));
        let held = elapsed < HOLD_MILLIS && within_reach(self.position, position, elapsed);
        if held && elapsed < RECHECK_MILLIS {
            return true;
        }
        if in_sight() {
            *self = Self::new(position, now);
            return true;
        }
        held
    }
}

fn within_reach(from: [f32; 3], to: [f32; 3], elapsed: u64) -> bool {
    let step = std::array::from_fn(|axis| to[axis] - from[axis]);
    length_squared(step) <= (MAX_SPEED * elapsed as f32 / 1000.0).powi(2)
}

fn length_squared(vector: [f32; 3]) -> f32 {
    vector.iter().map(|value| value * value).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turning_camera_is_followed_until_it_stops() {
        let offset = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [3.0 * cos, 3.0 * sin, 1.0]
        };
        let mut turn = None;
        Turn::track(&mut turn, offset(170.0), 1000);
        assert_eq!(turn.as_ref().unwrap().ahead(offset(170.0), 50, 1000), None);
        Turn::track(&mut turn, offset(180.0), 1050);
        let ahead = turn
            .as_ref()
            .unwrap()
            .ahead(offset(180.0), 50, 1060)
            .unwrap();
        for (found, expected) in ahead.into_iter().zip(offset(240.0)) {
            assert!((found - expected).abs() < 0.01, "{ahead:?}");
        }
        Turn::track(&mut turn, offset(180.0), 1200);
        assert_eq!(turn.unwrap().ahead(offset(180.0), 50, 1200), None);
    }

    #[test]
    fn a_peek_from_standstill_is_predicted_from_its_first_step() {
        let mut walker = Motion::new([0.0; 3], 1000, false);
        walker.track([0.0; 3], 5000, 50);
        walker.track([0.05, 0.0, 0.0], 5060, 50);
        let [x, ..] = walker.offset(5060).unwrap();
        assert!((x - 2.8).abs() < 0.001);
        walker.track([0.1, 0.0, 0.0], 5160, 50);
        walker.track([0.2, 0.0, 0.0], 5260, 50);
        walker.track([0.3, 0.0, 0.0], 5360, 50);
        let [x, ..] = walker.offset(5360).unwrap();
        assert!((x - 0.4).abs() < 0.001);

        let mut car = Motion::new([0.0; 3], 1000, true);
        car.track([0.1, 0.0, 0.0], 5060, 50);
        let [x, ..] = car.offset(5060).unwrap();
        assert!((x - 0.4).abs() < 0.001);
    }

    #[test]
    fn only_steady_movement_is_predicted() {
        let mut motion = Motion::new([0.0; 3], 1000, false);
        assert_eq!(motion.offset(1000), None);
        motion.track([0.7, 0.0, 0.0], 1100, 50);
        let [x, y, z] = motion.offset(1100).unwrap();
        assert!((x - 2.8).abs() < 0.001);
        assert_eq!([y, z], [0.0; 2]);
        assert_eq!(motion.offset(1501), None);

        motion.track([1.4, 0.0, 0.0], 1200, 5000);
        let [x, ..] = motion.offset(1200).unwrap();
        assert!((x - 4.2).abs() < 0.001);
        motion.track([101.4, 0.0, 0.0], 1300, 50);
        assert_eq!(motion.offset(1300), None);
        motion.track([102.1, 0.0, 0.0], 1400, 50);
        assert!(motion.offset(1400).is_some());
        motion.track([102.1, 0.0, 0.0], 1500, 50);
        assert_eq!(motion.offset(1500), None);
    }
}
