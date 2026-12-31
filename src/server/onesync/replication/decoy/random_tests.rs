use super::*;

const PICK_MILLIS: u64 = 10_000;
const MAX_RANDOM: usize = 3;

#[derive(Default)]
pub(in crate::server::onesync::replication) struct RandomTests {
    picked: u64,
    announced: Option<bool>,
    times: BTreeMap<u16, u32>,
}

impl Replication {
    pub(in crate::server::onesync) fn random_suspect(&mut self, now: u64) -> Option<u16> {
        if !self.settings.random_tests {
            self.random_tests.announced = None;
            return None;
        }
        if now.saturating_sub(self.random_tests.picked) < PICK_MILLIS {
            return None;
        }
        self.random_tests.picked = now;
        if !self.settings.fog_of_war || !self.big || self.collision.is_none() {
            if self.random_tests.announced.is_none() {
                self.random_tests.announced = Some(false);
                crate::console::error!(
                    "sv_randomWhTest needs \"set onesync on\" and \"set sv_enableFogOfWar true\" in server.cfg. Restart the server after that."
                );
            }
            return None;
        }
        let trained = self.learner.trained();
        if self.random_tests.announced != Some(trained) {
            self.random_tests.announced = Some(trained);
            if trained {
                crate::console::info!("Random wallhack tests are running.");
            } else {
                crate::console::info!(
                    "Random wallhack tests start when the decoy has learned 20 minutes of movement from your players."
                );
            }
        }
        if !trained {
            return None;
        }
        let world = self.script_world.clone()?;
        if world.random_decoys() >= MAX_RANDOM {
            return None;
        }
        let shared = world.shared();
        let times = &mut self.random_tests.times;
        times.retain(|id, _| self.players.contains_key(id));
        let candidates: Vec<_> = self
            .players
            .iter()
            .filter(|(id, player)| {
                !self.decoys.contains_key(id)
                    && !shared.bypasses_fog(**id)
                    && player
                        .entity_id
                        .and_then(|entity| self.entities.get(&entity))
                        .is_some_and(on_foot)
            })
            .map(|(&id, _)| (times.get(&id).copied().unwrap_or_default(), id))
            .collect();
        let fewest = candidates.iter().map(|&(count, _)| count).min()?;
        let least: Vec<_> = candidates
            .into_iter()
            .filter(|&(count, _)| count == fewest)
            .collect();
        let (_, id) = least[random(least.len() as u64) as usize];
        Some(id)
    }

    pub(in crate::server::onesync) fn count_random_test(&mut self, id: u16) {
        *self.random_tests.times.entry(id).or_default() += 1;
    }
}
