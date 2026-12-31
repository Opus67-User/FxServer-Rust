use std::{collections::BTreeMap, sync::MutexGuard};

use serde::Serialize;

use super::{ScriptWorld, WorldEvent};

const MAX_RUNNING: usize = 8;
const MAX_MILLIS: u32 = 3_600_000;
const MIN_ROUNDS: u32 = 8;
const MAX_CHANCE: f64 = 0.01;
pub(crate) const NEEDS_ONESYNC: &str = "The decoy test needs OneSync with more than 128 player slots. Put \"set onesync on\" in server.cfg and restart the server.";
const NEEDS_FOG: &str = "The decoy test needs the Fog of War map. Put \"set sv_enableFogOfWar true\" in server.cfg and restart the server.";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::server::onesync) enum DecoySupport {
    #[default]
    NoOneSync,
    NoMap,
    Ready,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DecoyReport {
    pub(in crate::server::onesync) rounds: u32,
    pub(in crate::server::onesync) looked: u32,
    pub(in crate::server::onesync) control_rounds: u32,
    pub(in crate::server::onesync) control_looked: u32,
    pub(in crate::server::onesync) shots: u32,
    pub(in crate::server::onesync) suspicious: bool,
    pub(in crate::server::onesync) finished: bool,
}

#[derive(Clone)]
pub(crate) struct DecoyResult {
    pub(crate) player: u16,
    name: String,
    placed: bool,
    pub(crate) report: DecoyReport,
}

struct Running {
    result: DecoyResult,
    decoy: u16,
    millis: u32,
    place: Option<[f32; 3]>,
    stopped: bool,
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
    pub(in crate::server::onesync) stopped: bool,
}

fn in_world([x, y, z]: [f32; 3]) -> bool {
    [x, y].iter().all(|value| value.abs() < 27_000.0) && (-1_700.0..2_700.0).contains(&z)
}

impl DecoyReport {
    pub(in crate::server::onesync) fn record(&mut self, real: bool, looked: bool) {
        let (rounds, hits) = if real {
            (&mut self.rounds, &mut self.looked)
        } else {
            (&mut self.control_rounds, &mut self.control_looked)
        };
        *rounds += 1;
        *hits += u32::from(looked);
        self.suspicious = self.enough() && self.chance() < MAX_CHANCE;
    }

    fn enough(&self) -> bool {
        self.rounds >= MIN_ROUNDS && self.control_rounds >= MIN_ROUNDS
    }

    pub(in crate::server::onesync) fn chance(&self) -> f64 {
        let ln_factorial = |n: u32| (2..=n).map(|value| f64::from(value).ln()).sum::<f64>();
        let ln_choose = |n: u32, k: u32| ln_factorial(n) - ln_factorial(k) - ln_factorial(n - k);
        let looked = self.looked + self.control_looked;
        let missed = self.rounds + self.control_rounds - looked;
        let all = ln_choose(looked + missed, self.rounds);
        (self.looked..=looked.min(self.rounds))
            .filter(|count| self.rounds - count <= missed)
            .map(|count| {
                (ln_choose(looked, count) + ln_choose(missed, self.rounds - count) - all).exp()
            })
            .sum::<f64>()
            .min(1.0)
    }
}

impl DecoyResult {
    pub(crate) fn describe(&self) -> String {
        let DecoyReport {
            rounds,
            looked,
            control_rounds,
            control_looked,
            shots,
            ..
        } = self.report;
        let Self { name, player, .. } = self;
        if self.placed && rounds == 0 {
            return format!(
                "Decoy for {name} ({player}) was never shown. {name} was more than 300 m away, in another routing bucket, or nobody stood on foot to copy the look from."
            );
        }
        if self.placed {
            let looked = if looked == 0 { "no" } else { "yes" };
            return format!(
                "Decoy for {name} ({player}) ended. Looked at it through a wall: {looked}. Hits on the decoy: {shots}."
            );
        }
        let verdict = if self.report.suspicious {
            "SUSPICIOUS, probably sees through walls"
        } else if self.report.enough() {
            "no sign of seeing through walls"
        } else {
            "not enough data"
        };
        format!(
            "Decoy test of {name} ({player}): {verdict}. Looked at the decoy in {looked} of {rounds} rounds, at the same kind of empty place in {control_looked} of {control_rounds}. Hits on the decoy: {shots}."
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
        reserve_id: impl FnOnce() -> u16,
    ) -> Result<(), String> {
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
        if decoys.running.contains_key(&player) {
            return Err(format!(
                "A decoy test of {name} ({player}) is already running. Stop it with a duration of 0 and wait for playerDecoyResult."
            ));
        }
        if decoys.running.len() >= MAX_RUNNING {
            return Err(format!("Only {MAX_RUNNING} decoy tests can run at once."));
        }
        decoys.running.insert(
            player,
            Running {
                result: DecoyResult {
                    player,
                    name: name.to_owned(),
                    placed: place.is_some(),
                    report: DecoyReport::default(),
                },
                decoy: reserve_id(),
                millis,
                place,
                stopped: false,
            },
        );
        Ok(())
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
                stopped: test.stopped,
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

    pub(in crate::server::onesync) fn finish_decoy(&self, player: u16, finished: bool) {
        let mut decoys = self.decoys();
        let Some(Running { mut result, .. }) = decoys.running.remove(&player) else {
            return;
        };
        result.report.finished = finished;
        drop(decoys);
        self.read()
            .events
            .push_back(WorldEvent::DecoyFinished(result));
        self.0.changed.notify_one();
    }
}
