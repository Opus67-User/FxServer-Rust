use super::{
    learning::{CLIP_STEPS, Clip, Moment, shows},
    motion::Habits,
    rolls::{Roll, no_task, turned},
    *,
};

const TRIED_CLIPS: u64 = 48;
const CHECKED_IDEAS: usize = 2;
const ROLL_CHANCE: u64 = 8;
const TRIED_ROLLS: usize = 8;
const CHECKED_STEPS: usize = 2;
const STAND_HEIGHT: f32 = 1.0;
const HEAD_ROOM: f32 = 0.4;
const DEEPEST: f32 = 2.2;
const STEEPEST: f32 = 0.6;
const HOME_RANGE: f32 = 12.0;
const MISMATCH_COST: f32 = 1.5;
const STANDING_COST: f32 = 2.0;
const SHORTEST_WALK: f32 = 0.3;
const ANSWER_MILLIS: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Wander,
    Approach,
    Peek,
    Retreat,
}

pub(super) struct Brain {
    position: [f32; 3],
    heading: f32,
    last: Moment,
    pub(super) mode: Mode,
    mode_ends: u64,
    pub(super) edge: Option<[f32; 3]>,
    home: Option<[f32; 3]>,
    behavior: DecoyBehavior,
    pub(super) asked: Option<DecoyAction>,
    pub(super) unknown: Option<DecoyAction>,
    directed: bool,
    trying: bool,
    failed: bool,
    ends: Option<u64>,
    room: Option<NodeData>,
    pub(super) view: Option<NodeData>,
    pub(super) planned: u64,
    ideas: Vec<Idea>,
    rolls: usize,
}

struct Idea {
    cost: f32,
    clip: Clip,
    walk: Walk,
    roll: Option<Arc<Roll>>,
}

struct Walk {
    points: Vec<[f32; 2]>,
    headings: Vec<f32>,
}

fn walk(brain: &Brain, clip: &Clip, bias: f32) -> Walk {
    let [mut x, mut y, _] = brain.position;
    let mut heading = brain.heading;
    let mut walk = Walk {
        points: Vec::with_capacity(clip.len()),
        headings: Vec::with_capacity(clip.len()),
    };
    for moment in clip {
        heading = wrap_angle(heading + moment.turn + bias / clip.len() as f32);
        let (sin, cos) = heading.sin_cos();
        let [side, front] = moment.ahead;
        x += side * cos - front * sin;
        y += side * sin + front * cos;
        walk.points.push([x, y]);
        walk.headings.push(heading);
    }
    walk
}

pub(super) fn walkable(map: MapView, from @ [_, _, z]: [f32; 3], [x, y]: [f32; 2]) -> Option<f32> {
    if (from[0] - x).hypot(from[1] - y) < 0.05 {
        return Some(z);
    }
    let [dx, dy] = [x - from[0], y - from[1]];
    let scale = CLEARANCE / dx.hypot(dy);
    let open = [0.0, -HEAD_ROOM].into_iter().all(|height| {
        [0.0, -scale, scale].into_iter().all(|side| {
            let beside = |[x, y]: [f32; 2]| [x + dy * side, y - dx * side, z + height];
            map.clear_segment(beside([from[0], from[1]]), beside([x, y]))
        })
    });
    if !open || !has_room(map, [x, y, z]) {
        return None;
    }
    let top = [x, y, z + HEAD_ROOM];
    let clear_to = |depth: f32| map.clear_segment(top, [x, y, top[2] - depth]);
    if clear_to(DEEPEST) {
        return None;
    }
    let (mut clear, mut blocked) = (0.0, DEEPEST);
    for _ in 0..6 {
        let middle = (clear + blocked) / 2.0;
        if clear_to(middle) {
            clear = middle;
        } else {
            blocked = middle;
        }
    }
    let height = top[2] - (clear + blocked) / 2.0 + STAND_HEIGHT;
    ((height - z).abs() <= STEEPEST).then_some(height)
}

fn exposed_place(map: MapView, camera: [f32; 3], from: [f32; 3]) -> Option<[f32; 3]> {
    [1.5, 3.0, 4.5, 6.0, 8.0, 11.0, 15.0]
        .into_iter()
        .find_map(|radius| {
            (0..12)
                .map(|step| {
                    let (sin, cos) = (step as f32 * std::f32::consts::FRAC_PI_6).sin_cos();
                    [from[0] + cos * radius, from[1] + sin * radius, from[2]]
                })
                .find(|&place| {
                    map.clear_segment(from, place) && map.target_visible(camera, place, None)
                })
        })
}

fn view(template: &NodeData, pitch: f32, yaw: f32) -> Option<NodeData> {
    let mut output = BitOutput::default();
    output.write(3, 0);
    for angle in [pitch, yaw] {
        let value = (angle / TAU * 511.0).round() as i32;
        output.write(1, usize::from(value < 0));
        output.write(9, value.unsigned_abs().min(511) as usize);
    }
    let mut rest = template.reader();
    rest.skip(VIEW_BITS)?;
    let remaining = rest.remaining();
    output.copy_from(&mut rest, remaining)?;
    Some(NodeData {
        bits: output.bytes,
        len: output.offset,
    })
}

impl Brain {
    pub(super) fn new(
        position: [f32; 3],
        home: Option<[f32; 3]>,
        behavior: DecoyBehavior,
        room: Option<NodeData>,
        now: u64,
    ) -> Self {
        Self {
            position,
            heading: (random_part() - 0.5) * TAU,
            last: Moment::default(),
            mode: Mode::Wander,
            mode_ends: now,
            edge: None,
            home,
            behavior,
            asked: None,
            unknown: None,
            directed: false,
            trying: false,
            failed: false,
            ends: None,
            room,
            view: None,
            planned: now + STEP_MILLIS,
            ideas: Vec::new(),
            rolls: 0,
        }
    }

    pub(super) fn heading(&self) -> f32 {
        self.heading
    }

    pub(super) fn stop_at(&mut self, step: &Step, now: u64) {
        self.position = step.position;
        self.heading = step.heading;
        self.planned = now;
        self.ideas.clear();
        self.failed |= std::mem::take(&mut self.trying) || self.ends.take().is_some();
    }

    pub(super) fn busy(&self) -> bool {
        self.asked.is_some() || self.trying || self.ends.is_some()
    }

    pub(super) fn wants_to_think(&self, now: u64) -> bool {
        let ahead = if self.behavior.scripted || self.directed {
            DIRECTED_MILLIS
        } else {
            PLANNED_MILLIS
        };
        self.asked.is_some() || self.trying || self.planned < now + ahead
    }

    pub(super) fn answer(&mut self, now: u64) -> Option<bool> {
        if self.ends.is_some_and(|ends| ends <= now + ANSWER_MILLIS) {
            self.ends = None;
            return Some(true);
        }
        std::mem::take(&mut self.failed).then_some(false)
    }

    fn waited_edge(&self) -> Option<[f32; 3]> {
        self.edge
            .filter(|_| matches!(self.mode, Mode::Approach | Mode::Peek))
    }

    fn choose_mode(&mut self) {
        if self.planned < self.mode_ends && (self.edge.is_some() || self.mode == Mode::Wander) {
            return;
        }
        let (mode, shortest, longest) = match (self.mode, self.edge) {
            (_, None) => (Mode::Wander, 2000, 4000),
            (Mode::Wander, _) => (Mode::Approach, 2000, 6000),
            (Mode::Approach, _) => (Mode::Peek, 1000, 3000),
            (Mode::Peek, _) if random(3) == 0 => (Mode::Approach, 1000, 2000),
            (Mode::Peek, _) => (Mode::Retreat, 1000, 4000),
            (Mode::Retreat, _) if random(3) == 0 => (Mode::Wander, 1000, 3000),
            (Mode::Retreat, _) => (Mode::Approach, 1000, 4000),
        };
        self.mode = mode;
        self.mode_ends = self.planned + shortest + random(longest - shortest);
    }

    fn cost(&self, clip: &Clip, walk: &Walk) -> f32 {
        let last = walk.points.len() - 1;
        let [x, y] = walk.points[last];
        let to_edge = |edge: [f32; 3]| (edge[0] - x).hypot(edge[1] - y);
        let goal = match (self.mode, self.edge) {
            (Mode::Approach, Some(edge)) => to_edge(edge),
            (Mode::Retreat, Some(edge)) => -to_edge(edge),
            (Mode::Peek, Some(edge)) => {
                let travel = (x - self.position[0]).hypot(y - self.position[1]);
                let wanted = (self.position[0] - edge[0]).atan2(edge[1] - self.position[1]);
                travel + wrap_angle(walk.headings[last] - wanted).abs()
            }
            _ => 0.0,
        };
        let travel = (x - self.position[0]).hypot(y - self.position[1]);
        let standing = if self.mode != Mode::Peek && travel < SHORTEST_WALK {
            STANDING_COST
        } else {
            0.0
        };
        let [side, front] = clip[0].ahead;
        let [last_side, last_front] = self.last.ahead;
        let mismatch = (side - last_side).hypot(front - last_front);
        goal + standing + mismatch * MISMATCH_COST + random_part()
    }
}

impl Replication {
    fn follow(
        &self,
        brain: &Brain,
        walk: &Walk,
        map: MapView,
        recipient: &Recipient,
        now: u64,
    ) -> Option<Vec<f32>> {
        let hidden = |place, reach| self.stays_hidden(map, recipient, place, reach, now);
        let mut from = brain.position;
        let mut heights = Vec::with_capacity(walk.points.len());
        let mut passed = Vec::with_capacity(walk.points.len().div_ceil(CHECKED_STEPS));
        for part in walk.points.chunks(CHECKED_STEPS) {
            let [x, y] = part[part.len() - 1];
            let height = walkable(map, from, [x, y])?;
            heights.extend((1..=part.len()).map(|step| {
                let along = step as f32 / part.len() as f32;
                from[2] + (height - from[2]) * along
            }));
            from = [x, y, height];
            let stays = brain
                .home
                .is_none_or(|home| distance(home, from) <= HOME_RANGE);
            if !stays || !brain.behavior.stays_when_seen && !hidden(from, None) {
                return None;
            }
            passed.push(from);
        }
        (brain.behavior.stays_when_seen
            || passed
                .into_iter()
                .rev()
                .all(|place| hidden(place, Some(HOLD_REACH))))
        .then_some(heights)
    }

    fn ideas(&self, brain: &Brain) -> Vec<Idea> {
        let habits = Habits::recall(&self.learner, |_| true);
        let mut ideas: Vec<_> = (0..TRIED_CLIPS)
            .map_while(|_| habits.imagine(&brain.last))
            .map(|clip| {
                let bias = (random(3) as f32 - 1.0) * FRAC_PI_2 * random_part();
                let walk = walk(brain, &clip, bias);
                Idea {
                    cost: brain.cost(&clip, &walk),
                    clip,
                    walk,
                    roll: None,
                }
            })
            .collect();
        ideas.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        let rolls = &self.learner.rolls;
        if brain.mode != Mode::Peek && !rolls.is_empty() && random(ROLL_CHANCE) == 0 {
            ideas.extend((0..TRIED_ROLLS).filter_map(|_| {
                let roll = &rolls[random(rolls.len() as u64) as usize];
                let clip = roll.clip_from(&brain.last, brain.heading, FRAC_PI_2)?;
                Some(Idea {
                    cost: 0.0,
                    walk: walk(brain, &clip, 0.0),
                    clip,
                    roll: Some(Arc::clone(roll)),
                })
            }));
        }
        ideas
    }

    fn scripted_ideas(&self, brain: &Brain, action: DecoyAction) -> Vec<Idea> {
        let mut ideas: Vec<_> = match action {
            DecoyAction::Roll | DecoyAction::RollLeft | DecoyAction::RollRight => self
                .learner
                .rolls
                .iter()
                .filter(|roll| roll.goes(action))
                .filter_map(|roll| {
                    let clip = roll.clip_from(&brain.last, brain.heading, PI)?;
                    Some(Idea {
                        cost: roll.turn_from(brain.heading).abs() + random_part(),
                        walk: walk(brain, &clip, 0.0),
                        clip,
                        roll: Some(Arc::clone(roll)),
                    })
                })
                .collect(),
            _ => {
                let habits = Habits::recall(&self.learner, |clip| shows(action, clip));
                let wanted = match action {
                    DecoyAction::WalkLeft => FRAC_PI_2,
                    DecoyAction::WalkRight => -FRAC_PI_2,
                    _ => 0.0,
                };
                (0..TRIED_CLIPS)
                    .map_while(|index| Some((index, habits.imagine(&brain.last)?)))
                    .map(|(index, clip)| {
                        let side = if index % 2 == 0 { PI } else { -PI };
                        let other = side * index as f32 / TRIED_CLIPS as f32;
                        let learned: f32 = clip.iter().map(|moment| moment.turn).sum();
                        let around = other.abs() > FRAC_PI_4;
                        let bias = if around { 0.0 } else { wanted + other } - learned;
                        let clip = if around {
                            turned(&brain.last, wanted + other, &clip)
                        } else {
                            clip
                        };
                        Idea {
                            cost: other.abs(),
                            walk: walk(brain, &clip, bias),
                            clip,
                            roll: None,
                        }
                    })
                    .collect()
            }
        };
        ideas.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        ideas
    }

    pub(super) fn think(
        &self,
        brain: &mut Brain,
        map: MapView,
        recipient: &Recipient,
        now: u64,
    ) -> Vec<Step> {
        brain.planned = brain.planned.max(now);
        if brain.ideas.is_empty() {
            if let Some(action) = brain.asked.take() {
                brain.directed = true;
                let turn = match action {
                    DecoyAction::Stand => Some(0.0),
                    DecoyAction::TurnLeft => Some(FRAC_PI_2),
                    DecoyAction::TurnRight => Some(-FRAC_PI_2),
                    _ => None,
                };
                if let Some(turn) = turn {
                    let steps = self.stand(brain, turn, CLIP_STEPS);
                    brain.ends = Some(brain.planned);
                    return steps;
                }
                brain.ideas = self.scripted_ideas(brain, action);
                if brain.ideas.is_empty() {
                    brain.unknown = Some(action);
                    brain.failed = true;
                    return Vec::new();
                }
                brain.trying = true;
            } else if brain.behavior.scripted {
                return self.stand(brain, 0.0, 1);
            } else {
                brain.directed = false;
                brain.edge = recipient
                    .fog_origin(map)
                    .and_then(|camera| exposed_place(map, camera, brain.position));
                brain.choose_mode();
                brain.ideas = self.ideas(brain);
            }
        }
        let mut ideas = std::mem::take(&mut brain.ideas);
        let chosen = std::iter::from_fn(|| ideas.pop())
            .take(CHECKED_IDEAS)
            .find_map(|idea| {
                let heights = self.follow(brain, &idea.walk, map, recipient, now)?;
                Some((idea, heights))
            });
        let Some((mut idea, heights)) = chosen else {
            if !brain.trying && !ideas.is_empty() && brain.planned > now + 2 * STEP_MILLIS {
                brain.ideas = ideas;
                return Vec::new();
            }
            if brain.trying {
                brain.trying = !ideas.is_empty();
                brain.failed = ideas.is_empty();
                brain.ideas = ideas;
                return if brain.planned < now + DIRECTED_MILLIS {
                    self.stand(brain, 0.0, 1)
                } else {
                    Vec::new()
                };
            }
            return self.rest(brain);
        };
        brain.rolls += usize::from(idea.roll.is_some());
        let steps = idea
            .clip
            .iter()
            .enumerate()
            .map(|(index, moment)| {
                let [x, y] = idea.walk.points[index];
                let heading = idea.walk.headings[index];
                let yaw = wrap_angle(heading + moment.look);
                let look = brain
                    .view
                    .as_ref()
                    .and_then(|template| view(template, moment.pitch, yaw));
                let [task, data] = match &idea.roll {
                    Some(roll) => roll.nodes(index, brain.rolls),
                    None => [Some(no_task()), None],
                };
                Step::at(
                    [x, y, heights[index]],
                    heading,
                    brain.planned + index as u64 * STEP_MILLIS,
                )
                .with(MOVEMENT, moment.movement.clone())
                .with(TASKS, task)
                .with(TASK_DATA, data)
                .with(CAMERA, look)
                .with(DYNAMIC_STATE, brain.room.clone())
                .waiting_at(brain.waited_edge())
            })
            .collect();
        let last = idea.clip.len() - 1;
        let [x, y] = idea.walk.points[last];
        brain.position = [x, y, heights[last]];
        brain.heading = idea.walk.headings[last];
        brain.planned += idea.clip.len() as u64 * STEP_MILLIS;
        brain.last = idea.clip.swap_remove(last);
        if std::mem::take(&mut brain.trying) {
            brain.ends = Some(brain.planned);
        }
        steps
    }

    pub(super) fn rest(&self, brain: &mut Brain) -> Vec<Step> {
        if brain.behavior.scripted {
            return self.stand(brain, 0.0, 1);
        }
        let turn = if random(3) == 0 {
            (random_part() - 0.5) * FRAC_PI_2
        } else {
            0.0
        };
        self.stand(brain, turn, CLIP_STEPS)
    }

    fn stand(&self, brain: &mut Brain, turn: f32, length: usize) -> Vec<Step> {
        let idle = self
            .learner
            .lessons
            .iter()
            .flat_map(|lesson| lesson.clip.iter())
            .min_by(|a, b| a.speed().total_cmp(&b.speed()))
            .and_then(|moment| moment.movement.clone());
        let count = if turn.abs() > FRAC_PI_4 {
            CLIP_STEPS
        } else {
            1
        };
        let start = brain.heading;
        brain.heading = wrap_angle(start + turn);
        let steps = (0..count)
            .map(|index| {
                let heading = start + turn * (index + 1) as f32 / count as f32;
                let at = brain.planned + index as u64 * STEP_MILLIS;
                Step::at(brain.position, wrap_angle(heading), at)
                    .with(TASKS, Some(no_task()))
                    .with(MOVEMENT, idle.clone())
                    .with(DYNAMIC_STATE, brain.room.clone())
                    .waiting_at(brain.waited_edge())
            })
            .collect();
        brain.last.ahead = [0.0; 2];
        brain.last.turn = 0.0;
        brain.planned += length as u64 * STEP_MILLIS;
        steps
    }
}
