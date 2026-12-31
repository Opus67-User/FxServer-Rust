use super::{
    learning::{CLIP_STEPS, Clip},
    *,
};

const CLIP_MILLIS: u64 = CLIP_STEPS as u64 * STEP_MILLIS;
const TRIED_CLIPS: u64 = 48;
const CHECKED_CLIPS: usize = 12;
const CHECKED_STEPS: usize = 2;
const STAND_HEIGHT: f32 = 1.0;
const HEAD_ROOM: f32 = 0.4;
const DEEPEST: f32 = 2.2;
const STEEPEST: f32 = 0.6;
const HOME_RANGE: f32 = 12.0;
const MISMATCH_COST: f32 = 1.5;
const STANDING_COST: f32 = 1.0;
const SHORTEST_WALK: f32 = 0.3;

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
    speed: [f32; 2],
    pub(super) mode: Mode,
    mode_ends: u64,
    pub(super) edge: Option<[f32; 3]>,
    home: Option<[f32; 3]>,
    room: Option<NodeData>,
    pub(super) view: Option<NodeData>,
    pub(super) planned: u64,
}

struct Walk {
    points: [[f32; 2]; CLIP_STEPS],
    headings: [f32; CLIP_STEPS],
}

fn random_part() -> f32 {
    random(1001) as f32 / 1000.0
}

fn walk(brain: &Brain, clip: &Clip, bias: f32) -> Walk {
    let [mut x, mut y, _] = brain.position;
    let mut heading = brain.heading;
    let mut walk = Walk {
        points: [[0.0; 2]; CLIP_STEPS],
        headings: [0.0; CLIP_STEPS],
    };
    for (index, moment) in clip.iter().enumerate().take(CLIP_STEPS) {
        heading = wrap_angle(heading + moment.turn + bias / CLIP_STEPS as f32);
        let (sin, cos) = heading.sin_cos();
        let [side, front] = moment.ahead;
        x += side * cos - front * sin;
        y += side * sin + front * cos;
        walk.points[index] = [x, y];
        walk.headings[index] = heading;
    }
    walk
}

fn walkable(map: MapView, from @ [_, _, z]: [f32; 3], [x, y]: [f32; 2]) -> Option<f32> {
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
        room: Option<NodeData>,
        now: u64,
    ) -> Self {
        Self {
            position,
            heading: (random_part() - 0.5) * TAU,
            speed: [0.0; 2],
            mode: Mode::Wander,
            mode_ends: now,
            edge: None,
            home,
            room,
            view: None,
            planned: now + STEP_MILLIS,
        }
    }

    pub(super) fn heading(&self) -> f32 {
        self.heading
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
        let [x, y] = walk.points[CLIP_STEPS - 1];
        let to_edge = |edge: [f32; 3]| (edge[0] - x).hypot(edge[1] - y);
        let goal = match (self.mode, self.edge) {
            (Mode::Approach, Some(edge)) => to_edge(edge),
            (Mode::Retreat, Some(edge)) => -to_edge(edge),
            (Mode::Peek, Some(edge)) => {
                let travel = (x - self.position[0]).hypot(y - self.position[1]);
                let wanted = (self.position[0] - edge[0]).atan2(edge[1] - self.position[1]);
                travel + wrap_angle(walk.headings[CLIP_STEPS - 1] - wanted).abs()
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
        let mismatch = (side - self.speed[0]).hypot(front - self.speed[1]);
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
    ) -> Option<[f32; CLIP_STEPS]> {
        let mut from = brain.position;
        let mut heights = [0.0; CLIP_STEPS];
        for part in 0..CLIP_STEPS / CHECKED_STEPS {
            let first = part * CHECKED_STEPS;
            let [x, y] = walk.points[first + CHECKED_STEPS - 1];
            let height = walkable(map, from, [x, y])?;
            for step in 0..CHECKED_STEPS {
                let along = (step + 1) as f32 / CHECKED_STEPS as f32;
                heights[first + step] = from[2] + (height - from[2]) * along;
            }
            from = [x, y, height];
            let last = first + CHECKED_STEPS == CLIP_STEPS;
            let reach = last.then_some(HOLD_REACH);
            let stays = brain
                .home
                .is_none_or(|home| distance(home, from) <= HOME_RANGE);
            if !stays || !self.stays_hidden(map, recipient, from, reach, brain.home.is_some(), now)
            {
                return None;
            }
        }
        Some(heights)
    }

    pub(super) fn think(
        &self,
        brain: &mut Brain,
        map: MapView,
        recipient: &Recipient,
        now: u64,
    ) -> Vec<Step> {
        brain.edge = recipient
            .fog_origin(map)
            .and_then(|camera| exposed_place(map, camera, brain.position));
        brain.choose_mode();
        let lessons = &self.learner.lessons;
        let mut ideas = Vec::new();
        if !lessons.is_empty() {
            for _ in 0..TRIED_CLIPS {
                let clip = &*lessons[random(lessons.len() as u64) as usize].clip;
                let bias = (random(3) as f32 - 1.0) * FRAC_PI_2 * random_part();
                let walk = walk(brain, clip, bias);
                ideas.push((brain.cost(clip, &walk), clip, walk));
            }
            ideas.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
        }
        let chosen = ideas
            .into_iter()
            .take(CHECKED_CLIPS)
            .find_map(|(_, clip, walk)| {
                let heights = self.follow(brain, &walk, map, recipient, now)?;
                Some((clip, walk, heights))
            });
        let steps = match &chosen {
            Some((clip, walk, heights)) => (0..CLIP_STEPS)
                .map(|index| {
                    let [x, y] = walk.points[index];
                    let moment = &clip[index];
                    let yaw = wrap_angle(walk.headings[index] + moment.look);
                    let look = brain
                        .view
                        .as_ref()
                        .and_then(|template| view(template, moment.pitch, yaw));
                    Step::at(
                        [x, y, heights[index]],
                        walk.headings[index],
                        brain.planned + index as u64 * STEP_MILLIS,
                    )
                    .with(MOVEMENT, moment.movement.clone())
                    .with(CAMERA, look)
                    .with(DYNAMIC_STATE, brain.room.clone())
                    .waiting_at(brain.waited_edge())
                })
                .collect(),
            None => self.stand(brain),
        };
        if let Some((clip, walk, heights)) = &chosen {
            let last = CLIP_STEPS - 1;
            let [x, y] = walk.points[last];
            brain.position = [x, y, heights[last]];
            brain.heading = walk.headings[last];
            brain.speed = clip[last].ahead;
        } else {
            brain.speed = [0.0; 2];
        }
        brain.planned += CLIP_MILLIS;
        steps
    }

    fn stand(&self, brain: &mut Brain) -> Vec<Step> {
        if random(3) == 0 {
            brain.heading = wrap_angle(brain.heading + (random_part() - 0.5) * FRAC_PI_2);
        }
        let idle = self
            .learner
            .lessons
            .iter()
            .flat_map(|lesson| lesson.clip.iter())
            .min_by(|a, b| a.speed().total_cmp(&b.speed()))
            .and_then(|moment| moment.movement.clone());
        let step = Step::at(brain.position, brain.heading, brain.planned)
            .with(MOVEMENT, idle)
            .with(DYNAMIC_STATE, brain.room.clone())
            .waiting_at(brain.waited_edge());
        vec![step]
    }
}
