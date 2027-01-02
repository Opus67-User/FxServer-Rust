use std::{
    collections::BTreeMap,
    sync::MutexGuard,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{ScriptWorld, WorldEvent};
use crate::server::onesync::replication::{Outcome, STREAM_IN_DISTANCE};

const MAX_RUNNING: usize = 8;
const SHOT_PAUSE: Duration = Duration::from_millis(200);
const RANDOM_TEST_MILLIS: i32 = 900_000;
const MAX_MILLIS: u32 = 3_600_000;
const MIN_ROUNDS: u32 = 8;
const MAX_CHANCE: f64 = 0.005;
const MAX_RANDOM_CHANCE: f64 = 0.0005;
pub(crate) const NEEDS_ONESYNC: &str = "The decoy test needs OneSync with more than 128 player slots. Put \"set onesync on\" in server.cfg and restart the server.";
const NEEDS_FOG: &str = "The decoy test needs the Fog of War map. Put \"set sv_enableFogOfWar true\" in server.cfg and restart the server.";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::server::onesync) enum DecoySupport {
    #[default]
    NoOneSync,
    NoMap,
    Ready,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DecoyAction {
    Stand,
    TurnLeft,
    TurnRight,
    Walk,
    WalkLeft,
    WalkRight,
    Run,
    Roll,
    RollLeft,
    RollRight,
    Jump,
    Stop,
    Face([f32; 3]),
    Heading(f32),
    WalkTo([f32; 3]),
    RunTo([f32; 3]),
    Move([f32; 3]),
    Pose(DecoyPose, Option<u32>),
    Change(DecoyChange),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DecoyPose {
    HandsUp,
    Cower,
    Reload,
    Scenario(u8),
    Anim(DecoyAnim),
    Aim([f32; 3]),
    Shoot([f32; 3]),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DecoyAnim {
    pub(crate) dictionary: u32,
    pub(crate) clip: u32,
    pub(crate) flags: u32,
    pub(crate) blend_in: f32,
    pub(crate) blend_out: f32,
    pub(crate) start: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DecoyChange {
    Weapon(DecoyWeapon),
    Stealth(bool),
    Look(u16),
    Model(u32),
    Clothes {
        slot: u8,
        drawable: u8,
        texture: u8,
        collection: u32,
    },
    Prop {
        slot: u8,
        prop: Option<(u8, u8)>,
        collection: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DecoyWeapon {
    pub(in crate::server::onesync) hash: u32,
    pub(in crate::server::onesync) held: bool,
    pub(in crate::server::onesync) ammo: bool,
    pub(in crate::server::onesync) components: Vec<u32>,
}

const UPPER_BODY: u32 = 1 << 4;
const SECONDARY: u32 = 1 << 5;
const WHOLE_BODY_BONES: u32 = 0x0540_bb62;
const UPPER_BODY_BONES: u32 = 0xd899_21ae;
const WEAPONS: &str = include_str!("decoy_weapons.txt");
const SCENARIOS: &str = include_str!("decoy_scenarios.txt");

const ACTIONS: [(&str, DecoyAction); 12] = [
    ("stand", DecoyAction::Stand),
    ("turnLeft", DecoyAction::TurnLeft),
    ("turnRight", DecoyAction::TurnRight),
    ("walk", DecoyAction::Walk),
    ("walkLeft", DecoyAction::WalkLeft),
    ("walkRight", DecoyAction::WalkRight),
    ("run", DecoyAction::Run),
    ("roll", DecoyAction::Roll),
    ("rollLeft", DecoyAction::RollLeft),
    ("rollRight", DecoyAction::RollRight),
    ("jump", DecoyAction::Jump),
    ("stop", DecoyAction::Stop),
];

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DecoyBehavior {
    pub(in crate::server::onesync) stays_when_seen: bool,
    pub(in crate::server::onesync) scripted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DecoyReport {
    pub(in crate::server::onesync) rounds: u32,
    pub(in crate::server::onesync) looked: u32,
    pub(in crate::server::onesync) prefired: u32,
    pub(in crate::server::onesync) control_rounds: u32,
    pub(in crate::server::onesync) control_looked: u32,
    pub(in crate::server::onesync) control_prefired: u32,
    pub(in crate::server::onesync) shots: u32,
    pub(in crate::server::onesync) suspicious: bool,
    pub(in crate::server::onesync) random: bool,
    pub(in crate::server::onesync) finished: bool,
    #[serde(skip)]
    pub(in crate::server::onesync) aimed_millis: u64,
    #[serde(skip)]
    pub(in crate::server::onesync) aimed_shots: u32,
}

#[derive(Clone)]
pub(crate) struct DecoyResult {
    pub(crate) player: u16,
    name: String,
    placed: bool,
    stays_when_seen: bool,
    pub(crate) report: DecoyReport,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct DecoyShot {
    pub(in crate::server::onesync) hit: bool,
    pub(in crate::server::onesync) distance: f32,
    pub(in crate::server::onesync) random: bool,
}

#[derive(Clone, Default)]
enum Request {
    #[default]
    None,
    Asked(DecoyAction),
    Taken,
    Done(bool),
}

struct Running {
    result: DecoyResult,
    decoy: u16,
    millis: u32,
    place: Option<[f32; 3]>,
    behavior: DecoyBehavior,
    request: Request,
    shown: Option<[f32; 3]>,
    stopped: bool,
    next: Option<Box<Running>>,
    told: [Option<Instant>; 2],
}

#[derive(Default)]
pub(super) struct Decoys {
    support: DecoySupport,
    running: BTreeMap<u16, Running>,
}

pub(in crate::server::onesync) struct DecoyOrder {
    pub(in crate::server::onesync) player: u16,
    pub(in crate::server::onesync) decoy: u16,
    pub(in crate::server::onesync) millis: u32,
    pub(in crate::server::onesync) place: Option<[f32; 3]>,
    pub(in crate::server::onesync) behavior: DecoyBehavior,
    pub(in crate::server::onesync) stopped: bool,
    pub(in crate::server::onesync) random: bool,
}

pub(crate) fn in_world([x, y, z]: [f32; 3]) -> bool {
    [x, y].iter().all(|value| value.abs() < 27_000.0) && (-1_700.0..2_700.0).contains(&z)
}

impl DecoyAction {
    pub(crate) fn names() -> impl Iterator<Item = &'static str> {
        ACTIONS.into_iter().map(|(name, _)| name)
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        ACTIONS
            .into_iter()
            .find_map(|(known, action)| (known == name).then_some(action))
    }

    pub(in crate::server::onesync) fn name(&self) -> &'static str {
        match self {
            Self::WalkTo(_) => "walkTo",
            Self::RunTo(_) => "runTo",
            _ => ACTIONS
                .into_iter()
                .find_map(|(name, action)| (action == *self).then_some(name))
                .unwrap_or("this"),
        }
    }
}

impl DecoyAnim {
    pub(in crate::server::onesync) fn secondary(&self) -> bool {
        self.flags & SECONDARY != 0
    }

    pub(in crate::server::onesync) fn bones(&self) -> u32 {
        if self.flags & UPPER_BODY != 0 {
            UPPER_BODY_BONES
        } else {
            WHOLE_BODY_BONES
        }
    }
}

impl DecoyWeapon {
    pub(crate) fn known(hash: u32) -> Option<Self> {
        WEAPONS.lines().find_map(|row| {
            let mut words = row.split(' ');
            let name = words.next()?;
            (crate::hash::rage_hash(name.to_ascii_lowercase().bytes()) == hash).then(|| {
                let kind = words.next();
                Self {
                    hash,
                    held: kind.is_some(),
                    ammo: kind == Some("ammo"),
                    components: words
                        .filter_map(|word| u32::from_str_radix(word, 16).ok())
                        .collect(),
                }
            })
        })
    }
}

impl DecoyPose {
    pub(crate) fn scenario(name: &str) -> Option<Self> {
        SCENARIOS
            .lines()
            .filter_map(|row| row.split_once(' '))
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .and_then(|(_, index)| index.parse().ok())
            .map(Self::Scenario)
    }
}

impl DecoyBehavior {
    pub(crate) fn new(hide_when_seen: bool, ai: bool) -> Self {
        Self {
            stays_when_seen: !hide_when_seen,
            scripted: !ai,
        }
    }
}

impl Running {
    fn find(&mut self, decoy: u16) -> Option<&mut Self> {
        if self.decoy == decoy {
            return Some(self).filter(|test| !test.stopped);
        }
        self.next.as_mut()?.find(decoy)
    }
}

impl DecoyReport {
    pub(in crate::server::onesync) fn record(&mut self, outcome: Outcome) {
        let (rounds, looked, prefired) = if outcome.real {
            (&mut self.rounds, &mut self.looked, &mut self.prefired)
        } else {
            (
                &mut self.control_rounds,
                &mut self.control_looked,
                &mut self.control_prefired,
            )
        };
        *rounds += 1;
        *looked += u32::from(outcome.looked);
        *prefired += u32::from(outcome.prefired);
        self.suspicious = self.enough()
            && self.look_chance().min(self.prefire_chance())
                < if self.random {
                    MAX_RANDOM_CHANCE
                } else {
                    MAX_CHANCE
                };
    }

    pub(in crate::server::onesync) fn placed(&mut self, aimed: u64, shots: u32) {
        self.rounds = 1;
        self.aimed_millis = aimed;
        self.looked = u32::from(aimed >= 400);
        self.aimed_shots = shots;
        self.prefired = u32::from(shots > 0);
    }

    fn enough(&self) -> bool {
        self.rounds >= MIN_ROUNDS && self.control_rounds >= MIN_ROUNDS
    }

    pub(in crate::server::onesync) fn look_chance(&self) -> f64 {
        self.chance(self.looked, self.control_looked)
    }

    pub(in crate::server::onesync) fn prefire_chance(&self) -> f64 {
        self.chance(self.prefired, self.control_prefired)
    }

    fn chance(&self, real: u32, control: u32) -> f64 {
        let ln_factorial = |n: u32| (2..=n).map(|value| f64::from(value).ln()).sum::<f64>();
        let ln_choose = |n: u32, k: u32| ln_factorial(n) - ln_factorial(k) - ln_factorial(n - k);
        let hits = real + control;
        let misses = self.rounds + self.control_rounds - hits;
        let all = ln_choose(hits + misses, self.rounds);
        (real..=hits.min(self.rounds))
            .filter(|count| self.rounds - count <= misses)
            .map(|count| {
                (ln_choose(hits, count) + ln_choose(misses, self.rounds - count) - all).exp()
            })
            .sum::<f64>()
            .min(1.0)
    }
}

impl DecoyResult {
    pub(crate) fn worth_telling(&self) -> bool {
        !self.report.random || self.report.suspicious || self.report.shots > 0
    }

    pub(crate) fn describe(&self) -> String {
        let DecoyReport {
            rounds,
            looked,
            prefired,
            control_rounds,
            control_looked,
            control_prefired,
            shots,
            suspicious,
            ..
        } = self.report;
        let Self { name, player, .. } = self;
        if self.stays_when_seen && rounds == 0 {
            return format!(
                "Decoy for {name} ({player}) was never shown. {name} must be within {STREAM_IN_DISTANCE} m of the place in the same routing bucket, and some player must be on foot, because the decoy wears their look."
            );
        }
        if self.placed && rounds == 0 {
            return format!(
                "Decoy for {name} ({player}) was never shown, because {name} must never see it. It needs a wall between the two, 5 to 150 m of distance, and {name} on foot."
            );
        }
        if self.placed {
            let aimed = self.report.aimed_millis as f32 / 1000.0;
            let fired = self.report.aimed_shots;
            return format!(
                "Decoy for {name} ({player}) ended. Through the wall, {name} aimed at it for {aimed:.1} s and shot at it {fired} times. Hits on the decoy: {shots}. This alone proves nothing."
            );
        }
        let verdict = if suspicious {
            "SUSPICIOUS, probably sees through walls"
        } else if self.report.enough() {
            "no sign of seeing through walls"
        } else {
            "not enough data"
        };
        format!(
            "Decoy test of {name} ({player}): {verdict}. With the decoy: looked at it in {looked} and shot at it in {prefired} of {rounds} rounds. Without it, at the same kind of place: {control_looked} and {control_prefired} of {control_rounds}. Hits on the decoy: {shots}."
        )
    }
}

impl ScriptWorld {
    fn decoys(&self) -> MutexGuard<'_, Decoys> {
        self.0
            .decoys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn start_decoy(
        &self,
        player: u16,
        name: &str,
        duration: i32,
        place: Option<[f32; 3]>,
        behavior: DecoyBehavior,
        reserve_id: impl FnOnce() -> u16,
    ) -> Result<u16, String> {
        let Some(millis) = u32::try_from(duration)
            .ok()
            .filter(|millis| (1..=MAX_MILLIS).contains(millis))
        else {
            return Err(format!(
                "The duration must be a whole number of milliseconds from 1 to {MAX_MILLIS}, or 0 to stop."
            ));
        };
        if place.is_some_and(|place| !in_world(place)) {
            return Err("The coordinates are outside the world.".into());
        }
        if behavior.stays_when_seen && place.is_none() {
            return Err(
                "A decoy that stays when it is seen needs a place. Give x, y and z.".into(),
            );
        }
        let spawned = self.player_ped(player).is_some();
        let mut decoys = self.decoys();
        match decoys.support {
            DecoySupport::NoOneSync => return Err(NEEDS_ONESYNC.into()),
            DecoySupport::NoMap => return Err(NEEDS_FOG.into()),
            DecoySupport::Ready => {}
        }
        if !spawned {
            return Err(format!("{name} ({player}) has not spawned yet."));
        }
        let busy = decoys.running.get(&player);
        if busy.is_some_and(|test| !test.result.report.random || test.next.is_some()) {
            return Err(format!(
                "A decoy test of {name} ({player}) is already running. Stop it with a duration of 0 and wait for playerDecoyResult."
            ));
        }
        if decoys.running.len() >= MAX_RUNNING {
            return Err(format!("Only {MAX_RUNNING} decoy tests can run at once."));
        }
        let decoy = reserve_id();
        let test = Running {
            result: DecoyResult {
                player,
                name: name.to_owned(),
                placed: place.is_some(),
                stays_when_seen: behavior.stays_when_seen,
                report: DecoyReport::default(),
            },
            decoy,
            millis,
            place,
            behavior,
            request: Request::None,
            shown: None,
            stopped: false,
            next: None,
            told: [None; 2],
        };
        if let Some(random) = decoys.running.get_mut(&player) {
            random.stopped = true;
            random.next = Some(Box::new(test));
        } else {
            decoys.running.insert(player, test);
        }
        Ok(decoy)
    }

    pub(in crate::server::onesync) fn start_random_decoy(
        &self,
        player: u16,
        name: &str,
        reserve_id: impl FnOnce() -> u16,
    ) -> bool {
        if self.has_decoy(player) {
            return false;
        }
        let started = self
            .start_decoy(
                player,
                name,
                RANDOM_TEST_MILLIS,
                None,
                DecoyBehavior::default(),
                reserve_id,
            )
            .is_ok();
        if started {
            self.update_decoy(player, |report| report.random = true);
        }
        started
    }

    fn has_decoy(&self, player: u16) -> bool {
        self.decoys().running.contains_key(&player)
    }

    pub(in crate::server::onesync) fn random_decoys(&self) -> usize {
        self.decoys()
            .running
            .values()
            .filter(|test| test.result.report.random)
            .count()
    }

    fn control_decoy<T>(
        &self,
        player: u16,
        decoy: u16,
        control: impl FnOnce(&mut Running) -> T,
    ) -> Option<T> {
        let mut decoys = self.decoys();
        Some(control(decoys.running.get_mut(&player)?.find(decoy)?))
    }

    pub(crate) fn ask_decoy(&self, player: u16, decoy: u16, action: DecoyAction) -> Option<bool> {
        self.control_decoy(player, decoy, |test| {
            let free = matches!(test.request, Request::None);
            if free {
                test.request = Request::Asked(action);
            }
            free
        })
    }

    pub(crate) fn decoy_answer(&self, player: u16, decoy: u16) -> Option<Option<bool>> {
        self.control_decoy(player, decoy, |test| {
            let Request::Done(answer) = test.request else {
                return None;
            };
            test.request = Request::None;
            Some(answer)
        })
    }

    pub(crate) fn decoy_coords(&self, player: u16, decoy: u16) -> Option<Option<[f32; 3]>> {
        self.control_decoy(player, decoy, |test| test.shown)
    }

    #[cfg(test)]
    pub(crate) fn allow_decoys_for_test(&self) {
        self.decoys().support = DecoySupport::Ready;
    }

    #[cfg(test)]
    pub(crate) fn direct_decoy_for_test(&self, player: u16, place: [f32; 3]) {
        let mut decoys = self.decoys();
        let Some(test) = decoys.running.get_mut(&player) else {
            return;
        };
        if test.stopped {
            decoys.running.remove(&player);
        } else if let Request::Asked(action) = &test.request {
            let done = !matches!(action, DecoyAction::RollLeft);
            test.shown = Some(place);
            test.request = Request::Done(done);
        }
    }

    pub(in crate::server::onesync) fn exchange_decoy(
        &self,
        player: u16,
        shown: Option<[f32; 3]>,
        answer: Option<bool>,
        free: bool,
    ) -> Option<DecoyAction> {
        let mut decoys = self.decoys();
        let test = decoys.running.get_mut(&player)?;
        test.shown = shown;
        if let Some(answer) = answer {
            test.request = Request::Done(answer);
        }
        if !free || !matches!(test.request, Request::Asked(_)) {
            return None;
        }
        match std::mem::replace(&mut test.request, Request::Taken) {
            Request::Asked(action) => Some(action),
            _ => None,
        }
    }

    pub(crate) fn stop_decoy(&self, player: u16) -> bool {
        let mut decoys = self.decoys();
        let test = decoys.running.get_mut(&player);
        test.is_some_and(|test| !std::mem::replace(&mut test.stopped, true))
    }

    pub(in crate::server::onesync) fn decoy_orders(
        &self,
        support: DecoySupport,
    ) -> Vec<DecoyOrder> {
        let mut decoys = self.decoys();
        decoys.support = support;
        decoys
            .running
            .iter()
            .map(|(&player, test)| DecoyOrder {
                player,
                decoy: test.decoy,
                millis: test.millis,
                place: test.place,
                behavior: test.behavior,
                stopped: test.stopped,
                random: test.result.report.random,
            })
            .collect()
    }

    pub(in crate::server::onesync) fn update_decoy<T>(
        &self,
        player: u16,
        update: impl FnOnce(&mut DecoyReport) -> T,
    ) -> Option<T> {
        let mut decoys = self.decoys();
        Some(update(&mut decoys.running.get_mut(&player)?.result.report))
    }

    pub(crate) fn tell_decoy_shot(&self, player: u16, distance: f32, hit: bool) {
        let mut decoys = self.decoys();
        let Some(test) = decoys.running.get_mut(&player) else {
            return;
        };
        let told = &mut test.told[usize::from(hit)];
        if told.is_some_and(|told| told.elapsed() < SHOT_PAUSE) {
            return;
        }
        *told = Some(Instant::now());
        let shot = DecoyShot {
            hit,
            distance,
            random: test.result.report.random,
        };
        drop(decoys);
        self.read()
            .events
            .push_back(WorldEvent::DecoyShot(player, shot));
        self.0.changed.notify_one();
    }

    pub(in crate::server::onesync) fn finish_decoy(&self, player: u16, finished: bool) -> bool {
        let mut decoys = self.decoys();
        let Some(Running {
            mut result, next, ..
        }) = decoys.running.remove(&player)
        else {
            return false;
        };
        if let Some(next) = next {
            decoys.running.insert(player, *next);
        }
        result.report.finished = finished;
        let suspicious = result.report.suspicious;
        drop(decoys);
        self.read()
            .events
            .push_back(WorldEvent::DecoyFinished(result));
        self.0.changed.notify_one();
        suspicious
    }
}
