use std::collections::{BTreeMap, BTreeSet};

const ENTRIES: usize = 32;
const ENTRY_BYTES: usize = 4;
const GRID_BYTES: usize = ENTRIES * ENTRY_BYTES;
const UPDATE_INTERVAL_MS: u64 = 250;

type Sector = (i32, u8, u8);

#[derive(Default)]
pub(super) struct Population {
    sectors: BTreeMap<Sector, u16>,
    sent: BTreeMap<u16, [[u8; ENTRY_BYTES]; ENTRIES]>,
    next_update: u64,
}

impl Population {
    pub(super) fn remove(&mut self, player: u16) {
        self.sectors.retain(|_, owner| *owner != player);
        self.sent.remove(&player);
    }

    pub(super) fn update(
        &mut self,
        now: u64,
        positions: impl Iterator<Item = (u16, i32, [f32; 2])>,
    ) -> Vec<(u16, Vec<u8>)> {
        if now < self.next_update {
            return Vec::new();
        }
        self.next_update = now + UPDATE_INTERVAL_MS;
        let coverage: BTreeMap<_, _> = positions
            .map(|(player, bucket, [x, y])| (player, (bucket, sector_range(x), sector_range(y))))
            .collect();
        self.sectors.retain(|&(bucket, x, y), player| {
            coverage.get(player).is_some_and(|(group, xs, ys)| {
                *group == bucket && xs.contains(&x) && ys.contains(&y)
            })
        });
        for (&player, &(bucket, ref xs, ref ys)) in &coverage {
            for x in xs.clone() {
                for y in ys.clone() {
                    self.sectors.entry((bucket, x, y)).or_insert(player);
                }
            }
        }

        let mut updates = Vec::new();
        let recipients: BTreeSet<_> = coverage.keys().chain(self.sent.keys()).copied().collect();
        for player in recipients {
            let mut entries = [[0, 0, 255, 255]; ENTRIES];
            for (entry, (&(_, x, y), _)) in entries
                .iter_mut()
                .zip(self.sectors.iter().filter(|&(_, &owner)| owner == player))
            {
                entry[..2].copy_from_slice(&[x, y]);
                entry[2..].copy_from_slice(&player.to_le_bytes());
            }
            if self.sent.get(&player) != Some(&entries) {
                self.sent.insert(player, entries);
                let mut packet = Vec::with_capacity(8 + GRID_BYTES);
                packet.extend_from_slice(&0_u32.to_le_bytes());
                packet.extend_from_slice(&(GRID_BYTES as u32).to_le_bytes());
                packet.extend_from_slice(entries.as_flattened());
                updates.push((player, packet));
            }
        }
        updates
    }
}

fn sector_range(position: f32) -> std::ops::RangeInclusive<u8> {
    let index = |offset: f32| ((position + offset + 8192.0) / 150.0) as u8;
    index(-299.0)..=index(299.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_sectors_without_duplicate_owners_and_reassigns_on_disconnect() {
        let mut population = Population::default();
        let square = [195.17, -933.77];
        let updates = population.update(0, [(1, 0, square), (2, 0, square)].into_iter());
        assert_eq!(&updates[0].1[..8], &[0, 0, 0, 0, 128, 0, 0, 0]);
        assert_eq!(&updates[0].1[8..12], &[53, 46, 1, 0]);
        assert_eq!(&updates[1].1[8..12], &[0, 0, 255, 255]);
        assert!(
            population
                .update(250, [(1, 0, square), (2, 0, square)].into_iter())
                .is_empty()
        );
        population.remove(1);
        let updates = population.update(500, [(2, 0, square)].into_iter());
        assert_eq!(updates.len(), 1);
        assert_eq!(&updates[0].1[8..12], &[53, 46, 2, 0]);
    }
}
