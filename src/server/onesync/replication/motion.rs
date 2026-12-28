const SAMPLE_MILLIS: u64 = 100;
const STALE_MILLIS: u64 = 400;
const REACTION_MILLIS: u64 = 250;
const MAX_LEAD_MILLIS: u64 = 500;
const RECHECK_MILLIS: u64 = 150;
const HOLD_MILLIS: u64 = 600;
const MIN_SPEED: f32 = 0.5;
const MAX_SPEED: f32 = 150.0;
const RUN_SPEED: f32 = 12.0;
const DRIVE_SPEED: f32 = 75.0;
const SETTLE_MILLIS: u64 = 350;
const MAX_STRIDE_MILLIS: u64 = 500;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    position: [f32; 3],
    velocity: [f32; 3],
    sampled: u64,
    lead: u64,
    top_speed: f32,
}

impl Motion {
    pub(super) fn new(position: [f32; 3], now: u64, driving: bool) -> Self {
        Self {
            position,
            velocity: [0.0; 3],
            sampled: now,
            lead: REACTION_MILLIS,
            top_speed: if driving { DRIVE_SPEED } else { RUN_SPEED },
        }
    }

    pub(super) fn track(&mut self, position: [f32; 3], now: u64, latency: u64) {
        let elapsed = now.saturating_sub(self.sampled);
        if elapsed < SAMPLE_MILLIS {
            return;
        }
        let reachable = elapsed <= STALE_MILLIS && within_reach(self.position, position, elapsed);
        self.velocity = std::array::from_fn(|axis| {
            if reachable {
                (position[axis] - self.position[axis]) * 1000.0 / elapsed as f32
            } else {
                0.0
            }
        });
        self.position = position;
        self.sampled = now;
        self.lead = (REACTION_MILLIS + latency).min(MAX_LEAD_MILLIS);
    }

    pub(super) fn offset(&self, now: u64) -> Option<[f32; 3]> {
        let speed = length_squared(self.velocity).sqrt();
        let seconds = self.lead as f32 / 1000.0 * (self.top_speed / speed).min(1.0);
        (speed >= MIN_SPEED && now.saturating_sub(self.sampled) <= STALE_MILLIS)
            .then(|| self.velocity.map(|speed| speed * seconds))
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
    seen: u64,
}

impl Sighting {
    pub(super) fn new(position: [f32; 3], now: u64) -> Self {
        Self {
            position,
            seen: now,
        }
    }

    pub(super) fn stays(
        &mut self,
        position: [f32; 3],
        now: u64,
        in_sight: impl FnOnce() -> bool,
    ) -> bool {
        let elapsed = now.saturating_sub(self.seen);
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
    fn only_steady_movement_is_predicted() {
        let mut motion = Motion::new([0.0; 3], 1000, false);
        assert_eq!(motion.offset(1000), None);
        motion.track([0.7, 0.0, 0.0], 1100, 50);
        let [x, y, z] = motion.offset(1100).unwrap();
        assert!((x - 2.1).abs() < 0.001);
        assert_eq!([y, z], [0.0; 2]);
        assert_eq!(motion.offset(1501), None);

        motion.track([1.4, 0.0, 0.0], 1200, 5000);
        let [x, ..] = motion.offset(1200).unwrap();
        assert!((x - 3.5).abs() < 0.001);
        motion.track([101.4, 0.0, 0.0], 1300, 50);
        assert_eq!(motion.offset(1300), None);
        motion.track([102.1, 0.0, 0.0], 1400, 50);
        assert!(motion.offset(1400).is_some());
        motion.track([102.1, 0.0, 0.0], 1500, 50);
        assert_eq!(motion.offset(1500), None);
    }
}
