use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write,
    sync::MutexGuard,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{ScriptWorld, WorldEvent};

const MAX_RUNNING: usize = 8;
const MAX_FINISHED: usize = 16;
const MIN_ROUNDS: u32 = 8;
const MAX_CHANCE: f64 = 0.01;
pub(crate) const NEEDS_ONESYNC: &str = "The decoy test needs OneSync with more than 128 player slots. Put \"set onesync on\" in server.cfg and restart the server.\n";
const NEEDS_FOG: &str = "The decoy test needs the Fog of War map. Put \"set sv_enableFogOfWar true\" in server.cfg and restart the server.\n";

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
    pub(crate) report: DecoyReport,
}

struct Running {
    result: DecoyResult,
    decoy: u16,
    minutes: u16,
    ends: Instant,
    stopped: bool,
}

#[derive(Default)]
pub(super) struct Decoys {
    support: DecoySupport,
    running: BTreeMap<u16, Running>,
    finished: VecDeque<DecoyResult>,
}

pub(in crate::server::onesync) struct DecoyOrder {
    pub(in crate::server::onesync) player: u16,
    pub(in crate::server::onesync) decoy: u16,
    pub(in crate::server::onesync) minutes: u16,
    pub(in crate::server::onesync) stopped: bool,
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
        let verdict = if self.report.suspicious {
            "SUSPICIOUS, probably sees through walls"
        } else if self.report.enough() {
            "no sign of seeing through walls"
        } else {
            "not enough data"
        };
        format!(
            "Decoy test of {} ({}): {verdict}. Looked at the decoy in {looked} of {rounds} rounds, at the same kind of empty place in {control_looked} of {control_rounds}. Hits on the decoy: {shots}.",
            self.name, self.player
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
        minutes: u16,
        reserve_id: impl FnOnce() -> u16,
    ) -> String {
        let spawned = self.player_ped(player).is_some();
        let mut decoys = self.decoys();
        match decoys.support {
            DecoySupport::NoOneSync => return NEEDS_ONESYNC.into(),
            DecoySupport::NoMap => return NEEDS_FOG.into(),
            DecoySupport::Ready => {}
        }
        if !spawned {
            return format!("{name} ({player}) has not spawned yet.\n");
        }
        if decoys.running.contains_key(&player) {
            return format!("A decoy test of {name} ({player}) is already running.\n");
        }
        if decoys.running.len() >= MAX_RUNNING {
            return format!(
                "Only {MAX_RUNNING} decoy tests can run at once. Stop one with \"rustdecoy stop PLAYER_ID\".\n"
            );
        }
        decoys.running.insert(
            player,
            Running {
                result: DecoyResult {
                    player,
                    name: name.to_owned(),
                    report: DecoyReport::default(),
                },
                decoy: reserve_id(),
                minutes,
                ends: Instant::now() + Duration::from_secs(u64::from(minutes) * 60),
                stopped: false,
            },
        );
        format!("Decoy test of {name} ({player}) started for {minutes} minutes.\n")
    }

    pub(crate) fn stop_decoy(&self, player: u16) -> String {
        match self.decoys().running.get_mut(&player) {
            Some(test) => {
                test.stopped = true;
                format!(
                    "Decoy test of {} ({player}) stopped. The result follows in the server console.\n",
                    test.result.name
                )
            }
            None => format!("No decoy test of player {player} is running.\n"),
        }
    }

    pub(crate) fn list_decoys(&self) -> String {
        let decoys = self.decoys();
        let mut lines = String::new();
        for test in decoys.running.values() {
            let left = test.ends.saturating_duration_since(Instant::now());
            let minutes = left.as_secs().div_ceil(60);
            let text = test.result.describe();
            let _ = writeln!(lines, "Running, {minutes} min left. {text}");
        }
        for result in &decoys.finished {
            let state = if result.report.finished {
                "Finished"
            } else {
                "Stopped early"
            };
            let _ = writeln!(lines, "{state}. {}", result.describe());
        }
        if lines.is_empty() {
            lines.push_str(
                "No decoy tests. Start one with \"rustdecoy start PLAYER_ID [MINUTES]\".\n",
            );
        }
        lines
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
                minutes: test.minutes,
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
        if decoys.finished.len() == MAX_FINISHED {
            decoys.finished.pop_front();
        }
        decoys.finished.push_back(result.clone());
        drop(decoys);
        self.read()
            .events
            .push_back(WorldEvent::DecoyFinished(result));
        self.0.changed.notify_one();
    }
}
