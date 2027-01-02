use std::{collections::BTreeSet, fs, path::PathBuf};

use super::{
    rolls::{Roll, roll_task},
    *,
};

pub(super) const CLIP_STEPS: usize = 10;
const FILE: &str = "decoy-learning.bin";
const VERSION: u32 = 2;
const TRAINED_CLIPS: usize = 1200;
const MAX_ROOM_BITS: usize = 102 * 8;
const MAX_CLIPS: usize = 12_000;
const EARLIER: u16 = 0;
const REPLACE_TRIES: usize = 64;
const MAX_ROLLS: usize = 300;
const MAX_SPOTS: usize = 20_000;
const MAX_MOVEMENT_BITS: usize = 5 * 8;
const SAVE_MILLIS: u64 = 300_000;
const CELL_SIZE: f32 = 4.0;
const FASTEST: f32 = 0.9;
const HIGHEST_STEP: f32 = 0.3;
const STILL: f32 = 0.05;
const KEPT_STILL: u64 = 20;
const WALKING: f32 = 0.05;
const RUNNING: f32 = 0.25;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Moment {
    pub(super) ahead: [f32; 2],
    pub(super) turn: f32,
    pub(super) pitch: f32,
    pub(super) look: f32,
    pub(super) movement: Option<NodeData>,
}

pub(super) type Clip = Vec<Moment>;

pub(super) struct Lesson {
    pub(super) clip: Arc<Clip>,
    teacher: u16,
}

pub(super) struct Spot {
    pub(super) position: [f32; 3],
    pub(super) room: Option<NodeData>,
}

struct Trail {
    at: u64,
    position: [f32; 3],
    heading: f32,
    moments: Clip,
    rolling: bool,
    roll: Option<Roll>,
}

#[derive(Default)]
pub(in crate::server::onesync::replication) struct Learner {
    pub(super) lessons: Vec<Lesson>,
    pub(super) rolls: Vec<Arc<Roll>>,
    pub(super) spots: BTreeMap<[i32; 3], Spot>,
    shares: BTreeMap<u16, usize>,
    excluded: BTreeSet<u16>,
    build: u16,
    trails: BTreeMap<u16, Trail>,
    file: Option<PathBuf>,
    sampled: u64,
    saved: u64,
    changed: bool,
}

#[derive(Serialize, Deserialize)]
struct Memory<T, R> {
    version: u32,
    build: u16,
    clips: Vec<T>,
    spots: Vec<[f32; 3]>,
    #[serde(default = "Vec::new")]
    rolls: Vec<R>,
}

pub(super) fn shows(action: DecoyAction, clip: &[Moment]) -> bool {
    let speed = clip.iter().map(Moment::speed).sum::<f32>() / clip.len() as f32;
    match action {
        DecoyAction::Walk | DecoyAction::WalkLeft | DecoyAction::WalkRight => {
            (WALKING..RUNNING).contains(&speed)
        }
        DecoyAction::Run => speed >= RUNNING,
        _ => speed < WALKING,
    }
}

fn cell(position: [f32; 3]) -> [i32; 3] {
    position.map(|value| (value / CELL_SIZE).floor() as i32)
}

pub(super) fn fits(node: &NodeData, longest: usize) -> bool {
    node.len <= longest && node.bits.len() == node.len.div_ceil(8)
}

impl Moment {
    pub(super) fn valid(&self) -> bool {
        let [side, front] = self.ahead;
        [side, front, self.turn, self.pitch, self.look]
            .iter()
            .all(|value| value.abs() <= 7.0)
            && side.hypot(front) <= FASTEST
            && self
                .movement
                .as_ref()
                .is_none_or(|node| fits(node, MAX_MOVEMENT_BITS))
    }

    pub(super) fn speed(&self) -> f32 {
        self.ahead[0].hypot(self.ahead[1])
    }

    fn still(&self) -> bool {
        self.speed() < STILL / CLIP_STEPS as f32
    }
}

impl Learner {
    pub(super) fn trained(&self) -> bool {
        self.lessons.len() >= TRAINED_CLIPS
    }

    #[cfg(test)]
    pub(in crate::server::onesync::replication) fn repeat_for_test(&mut self, count: usize) {
        let clip = Arc::clone(&self.lessons[0].clip);
        self.lessons.resize_with(count, || Lesson {
            clip: Arc::clone(&clip),
            teacher: 2,
        });
        self.shares = BTreeMap::from([(2, count)]);
    }

    #[cfg(test)]
    pub(in crate::server::onesync::replication) fn shares_for_test(&self) -> Vec<(u16, usize)> {
        self.shares
            .iter()
            .map(|(&id, &count)| (id, count))
            .collect()
    }

    fn knows(&self, action: DecoyAction) -> bool {
        match action {
            DecoyAction::Stand | DecoyAction::TurnLeft | DecoyAction::TurnRight => true,
            DecoyAction::Roll | DecoyAction::RollLeft | DecoyAction::RollRight => {
                self.rolls.iter().any(|roll| roll.goes(action))
            }
            _ => self
                .lessons
                .iter()
                .any(|lesson| shows(action, &lesson.clip)),
        }
    }

    pub(super) fn warn_about_unknown(&self, actions: &[DecoyAction]) {
        let mut unknown = Vec::new();
        for &action in actions {
            if !unknown.contains(&action.name()) && !self.knows(action) {
                unknown.push(action.name());
            }
        }
        if !unknown.is_empty() {
            crate::console::error!(
                "The decoy has not learned this yet and stands still instead: {}. It learns when players on foot do it. Put \"set sv_decoyLearning true\" in server.cfg, so it learns all the time and remembers it.",
                unknown.join(", ")
            );
        }
    }

    pub(super) fn exclude(&mut self, id: u16) {
        self.excluded.insert(id);
        self.trails.remove(&id);
    }

    fn load(&mut self, path: PathBuf, build: u16) {
        self.file = Some(path.clone());
        self.build = build;
        let Ok(data) = fs::read(&path) else {
            return;
        };
        let memory = rmp_serde::from_slice::<Memory<Clip, Roll>>(&data)
            .ok()
            .filter(|memory| {
                memory.version == VERSION
                    && memory.build == build
                    && memory.clips.len() <= MAX_CLIPS
                    && memory.spots.len() <= MAX_SPOTS
                    && memory.rolls.len() <= MAX_ROLLS
                    && memory.rolls.iter().all(Roll::valid)
                    && memory
                        .clips
                        .iter()
                        .all(|clip| clip.len() == CLIP_STEPS && clip.iter().all(Moment::valid))
                    && memory.spots.iter().all(|&spot| in_world(spot))
            });
        let Some(memory) = memory else {
            crate::console::error!(
                "{} is damaged or from another version or game build. The decoy starts learning again.",
                path.display()
            );
            return;
        };
        self.shares.insert(EARLIER, memory.clips.len());
        self.lessons = memory
            .clips
            .into_iter()
            .map(|clip| Lesson {
                clip: Arc::new(clip),
                teacher: EARLIER,
            })
            .collect();
        self.rolls = memory.rolls.into_iter().map(Arc::new).collect();
        self.spots = memory
            .spots
            .into_iter()
            .map(|position| {
                let room = None;
                (cell(position), Spot { position, room })
            })
            .collect();
    }

    fn save(&mut self) {
        let Some(path) = self.file.clone() else {
            return;
        };
        let clips: Vec<_> = self
            .lessons
            .iter()
            .map(|lesson| Arc::clone(&lesson.clip))
            .collect();
        let spots = self.spots.values().map(|spot| spot.position).collect();
        let rolls = self.rolls.clone();
        let build = self.build;
        let write = move || {
            let temporary = path.with_extension("tmp");
            let memory = Memory {
                version: VERSION,
                build,
                clips: clips.iter().map(|clip| &**clip).collect(),
                spots,
                rolls: rolls.iter().map(|roll| &**roll).collect(),
            };
            let data = rmp_serde::to_vec(&memory).map_err(std::io::Error::other)?;
            fs::write(&temporary, data)?;
            fs::rename(&temporary, &path)
        };
        let _ = std::thread::Builder::new()
            .name("decoy-learning".into())
            .spawn(move || {
                if let Err(error) = write() {
                    crate::console::error!("Could not save {FILE}: {error}");
                }
            });
    }

    fn keep_clip(&mut self, teacher: u16, clip: Clip) {
        let quiet = clip.iter().all(Moment::still)
            && clip.iter().map(|moment| moment.turn.abs()).sum::<f32>() < STILL
            && (clip[0].look - clip[CLIP_STEPS - 1].look).abs() < STILL;
        if quiet && random(KEPT_STILL) != 0 {
            return;
        }
        let lesson = Lesson {
            clip: Arc::new(clip),
            teacher,
        };
        if self.lessons.len() < MAX_CLIPS {
            self.lessons.push(lesson);
        } else {
            let most = self
                .shares
                .iter()
                .max_by_key(|&(_, &count)| count)
                .map(|(&id, _)| id);
            let pick = || random(MAX_CLIPS as u64) as usize;
            let index = std::iter::repeat_with(pick)
                .take(REPLACE_TRIES)
                .find(|&index| Some(self.lessons[index].teacher) == most)
                .unwrap_or_else(pick);
            let replaced = std::mem::replace(&mut self.lessons[index], lesson).teacher;
            if let Some(count) = self.shares.get_mut(&replaced) {
                *count -= 1;
            }
            self.shares.retain(|_, count| *count > 0);
        }
        *self.shares.entry(teacher).or_default() += 1;
        self.changed = true;
    }

    fn keep_roll(&mut self, roll: Roll) {
        if !roll.valid() {
            return;
        }
        let roll = Arc::new(roll);
        if self.rolls.len() < MAX_ROLLS {
            self.rolls.push(roll);
        } else {
            self.rolls[random(MAX_ROLLS as u64) as usize] = roll;
        }
        self.changed = true;
    }

    fn observe(
        &mut self,
        id: u16,
        entity: &Entity,
        now: u64,
        grounded: impl Fn([f32; 3]) -> bool,
    ) -> Option<()> {
        let trail = self.trails.remove(&id);
        let position = entity.tree.decoded_position(PLAYER_TYPE)?;
        let heading = heading_of(entity)?;
        let rotation = entity.tree.camera()?.rotation;
        let task = roll_task(entity);
        let rolling = task.is_some();
        let mut moments = Vec::new();
        let mut roll = None;
        if let Some(before) = trail {
            let elapsed = now.saturating_sub(before.at).max(1);
            let scale = STEP_MILLIS as f32 / elapsed as f32;
            let [dx, dy] = [0, 1].map(|axis| (position[axis] - before.position[axis]) * scale);
            let (sin, cos) = heading.sin_cos();
            let moment = Moment {
                ahead: [dx * cos + dy * sin, dy * cos - dx * sin],
                turn: wrap_angle(heading - before.heading) * scale,
                pitch: rotation[0],
                look: wrap_angle(rotation[2] - heading),
                movement: entity.tree.nodes[MOVEMENT].clone(),
            };
            if elapsed < 5 * STEP_MILLIS
                && (position[2] - before.position[2]).abs() < HIGHEST_STEP
                && moment.valid()
            {
                let started = task.as_ref().filter(|_| !before.rolling);
                let started = started.map(|task| Roll::start(before.heading, task));
                if let Some(mut current) = before.roll.or(started) {
                    current.push(moment, task);
                    if rolling {
                        roll = Some(current);
                    } else {
                        self.keep_roll(current);
                    }
                } else if !rolling {
                    moments = before.moments;
                    moments.push(moment);
                }
                if moments.len() == CLIP_STEPS {
                    self.keep_clip(id, std::mem::take(&mut moments));
                }
                let key = cell(position);
                let known = self.spots.get(&key).is_some_and(|spot| spot.room.is_some());
                if !known && self.spots.len() < MAX_SPOTS && grounded(position) {
                    let room = entity.tree.nodes[DYNAMIC_STATE]
                        .clone()
                        .filter(|node| fits(node, MAX_ROOM_BITS));
                    self.changed |= self.spots.insert(key, Spot { position, room }).is_none();
                }
            }
        }
        self.trails.insert(
            id,
            Trail {
                at: now,
                position,
                heading,
                moments,
                rolling,
                roll,
            },
        );
        Some(())
    }
}

impl Replication {
    pub(in crate::server::onesync) fn learn(
        &mut self,
        now: u64,
        file: impl FnOnce() -> (PathBuf, u16),
    ) {
        let enabled = self.settings.decoy_learning || self.settings.random_tests;
        if !enabled && self.decoys.is_empty() {
            self.learner.trails.clear();
            return;
        }
        let mut learner = std::mem::take(&mut self.learner);
        if learner.file.is_none() {
            let (root, build) = file();
            learner.load(root.join(FILE), build);
            learner.saved = now;
        }
        if now.saturating_sub(learner.sampled) >= STEP_MILLIS {
            learner.sampled = now;
            let map = self
                .collision
                .as_ref()
                .map(CollisionMap::view)
                .filter(MapView::is_complete);
            let world = self.script_world.clone();
            let world = world.as_ref().map(|world| world.shared());
            for (&id, player) in &self.players {
                let normal = !learner.excluded.contains(&id)
                    && world.as_ref().is_none_or(|world| {
                        !world.player_hidden(id) && !world.script_bypasses_fog(id)
                    });
                let standing = player
                    .entity_id
                    .and_then(|entity| self.entities.get(&entity))
                    .filter(|entity| normal && stands(entity));
                let Some(entity) = standing else {
                    learner.trails.remove(&id);
                    continue;
                };
                learner.observe(id, entity, now, |[x, y, z]| {
                    map.is_some_and(|map| !map.clear_segment([x, y, z], [x, y, z - FLOOR_DEPTH]))
                });
            }
            learner.trails.retain(|id, _| self.players.contains_key(id));
            learner.excluded.retain(|id| self.players.contains_key(id));
        }
        if enabled && learner.changed && now.saturating_sub(learner.saved) >= SAVE_MILLIS {
            learner.saved = now;
            learner.changed = false;
            learner.save();
        }
        self.learner = learner;
    }
}
