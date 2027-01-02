use super::{
    learning::{Clip, Moment, fits},
    *,
};

const COMBAT_ROLL: usize = 3;
const SCRIPT_TASK_BITS: usize = 35;
const SEQUENCES: usize = 32;
const MAX_DATA_BITS: usize = 77 * 8;
const SHORTEST: usize = 4;
const LONGEST: usize = 20;
const TURN_STEPS: usize = 4;
const SIDEWAYS: f32 = 0.5;

pub(super) struct RollTask {
    state: u8,
    data: Option<NodeData>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Roll {
    heading: f32,
    state: u8,
    moments: Clip,
    data: Vec<Option<NodeData>>,
}

pub(super) fn roll_task(entity: &Entity) -> Option<RollTask> {
    let mut bits = entity.tree.nodes[TASKS].as_ref()?.reader();
    if bits.read(1)? != 0 {
        bits.skip(SCRIPT_TASK_BITS)?;
    }
    let slots = bits.read(8)?;
    for slot in (0..8).filter(|slot| slots & (1 << slot) != 0) {
        let kind = bits.read(10)?;
        let state = bits.read(7)? as u8;
        bits.skip(5)?;
        if kind == COMBAT_ROLL {
            let data = entity.tree.nodes[TASK_DATA + slot]
                .clone()
                .filter(|node| fits(node, MAX_DATA_BITS));
            return Some(RollTask { state, data });
        }
    }
    None
}

pub(super) fn no_task() -> NodeData {
    node(&[(9, 0)])
}

pub(super) fn turned(last: &Moment, turn: f32, clip: &Clip) -> Clip {
    let turning = (1..=TURN_STEPS).map(|step| {
        let speed = 1.0 - step as f32 / TURN_STEPS as f32;
        Moment {
            ahead: last.ahead.map(|ahead| ahead * speed),
            turn: turn / TURN_STEPS as f32,
            ..last.clone()
        }
    });
    turning.chain(clip.iter().cloned()).collect()
}

impl Roll {
    pub(super) fn start(heading: f32, task: &RollTask) -> Self {
        Self {
            heading,
            state: task.state,
            moments: Vec::new(),
            data: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, moment: Moment, task: Option<RollTask>) {
        if self.moments.len() <= LONGEST {
            self.moments.push(moment);
            self.data.push(task.and_then(|task| task.data));
        }
    }

    pub(super) fn valid(&self) -> bool {
        let steps = self.moments.len();
        (SHORTEST..=LONGEST).contains(&steps)
            && self.data.len() == steps
            && self.heading.abs() <= TAU
            && self.state < 1 << 7
            && self.moments.iter().all(Moment::valid)
            && self
                .data
                .iter()
                .flatten()
                .all(|node| fits(node, MAX_DATA_BITS))
    }

    pub(super) fn goes(&self, action: &DecoyAction) -> bool {
        let [mut x, mut y, mut heading] = [0.0_f32; 3];
        for moment in &self.moments {
            heading += moment.turn;
            let (sin, cos) = heading.sin_cos();
            let [side, front] = moment.ahead;
            x += side * cos - front * sin;
            y += side * sin + front * cos;
        }
        let view = self
            .moments
            .first()
            .map_or(0.0, |moment| moment.turn + moment.look);
        let left = ((-x).atan2(y) - view).sin();
        match action {
            DecoyAction::Roll => true,
            DecoyAction::RollLeft => left > SIDEWAYS,
            DecoyAction::RollRight => left < -SIDEWAYS,
            _ => false,
        }
    }

    pub(super) fn turn_from(&self, heading: f32) -> f32 {
        wrap_angle(self.heading - heading)
    }

    pub(super) fn clip_from(&self, last: &Moment, heading: f32, most: f32) -> Option<Clip> {
        let turn = self.turn_from(heading);
        if turn.abs() > most {
            return None;
        }
        Some(turned(last, turn, &self.moments))
    }

    pub(super) fn nodes(&self, step: usize, sequence: usize) -> [Option<NodeData>; 2] {
        let step = step.checked_sub(TURN_STEPS);
        match step.filter(|step| step + 1 < self.moments.len()) {
            Some(step) => {
                let task = node(&[
                    (1, 0),
                    (8, 1),
                    (10, COMBAT_ROLL),
                    (7, self.state.into()),
                    (5, sequence % SEQUENCES),
                ]);
                [Some(task), self.data[step].clone()]
            }
            None => [Some(no_task()), None],
        }
    }
}
