use std::{collections::BTreeMap, ops::RangeInclusive};

const ENTRIES: usize = 32;
const ENTRY_BYTES: usize = 4;
const ACQUIRE_DELAY_MS: u64 = 100;
const NO_OWNER: [u8; ENTRY_BYTES] = [0, 0, 255, 255];

type Tile = (u8, u8);
type Sector = (i32, Tile);

#[derive(Default)]
pub(super) struct Population {
    sectors: BTreeMap<Sector, u16>,
    players: BTreeMap<u16, Grid>,
}

#[derive(Default)]
struct Grid {
    pending: Option<Coverage>,
    coverage: Option<Coverage>,
    entries: [Option<Tile>; ENTRIES],
    waiting: BTreeMap<Tile, u64>,
    snapshot_pending: bool,
}

#[derive(PartialEq)]
struct Coverage {
    bucket: i32,
    xs: RangeInclusive<u8>,
    ys: RangeInclusive<u8>,
}

impl Coverage {
    fn contains(&self, (x, y): Tile) -> bool {
        self.xs.contains(&x) && self.ys.contains(&y)
    }

    fn tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        self.xs
            .clone()
            .flat_map(|x| self.ys.clone().map(move |y| (x, y)))
    }
}

impl Grid {
    fn clear(&mut self, sectors: &mut BTreeMap<Sector, u16>) {
        if let Some(Coverage { bucket, .. }) = self.coverage.take() {
            for tile in self.entries.iter_mut().filter_map(Option::take) {
                sectors.remove(&(bucket, tile));
            }
        }
        self.waiting.clear();
    }

    fn snapshot(&self, player: u16) -> Vec<u8> {
        let entries = self.entries.map(|tile| wire_entry(tile, player));
        packet(0, entries.as_flattened())
    }
}

impl Population {
    pub(super) fn owned_tiles(&self, player: u16, bucket: i32) -> impl Iterator<Item = Tile> + '_ {
        self.players
            .get(&player)
            .filter(move |grid| {
                grid.coverage
                    .as_ref()
                    .is_some_and(|area| area.bucket == bucket)
            })
            .into_iter()
            .flat_map(|grid| grid.entries.iter().flatten().copied())
    }

    pub(super) fn owns_sector(&self, player: u16, bucket: i32, position: [f32; 2]) -> bool {
        self.sector_owner(bucket, position) == Some(player)
    }

    pub(super) fn sector_owner(&self, bucket: i32, [x, y]: [f32; 2]) -> Option<u16> {
        let tile = |position: f32| {
            let sector = sector_coordinate(position);
            (position.is_finite() && sector < 256.0).then_some(sector as u8)
        };
        let (Some(x), Some(y)) = (tile(x), tile(y)) else {
            return None;
        };
        self.sectors.get(&(bucket, (x, y))).copied()
    }

    pub(super) fn remove(&mut self, player: u16) {
        if let Some(mut grid) = self.players.remove(&player) {
            grid.clear(&mut self.sectors);
        }
    }

    pub(super) fn resend_snapshot(&mut self, player: u16) {
        if let Some(grid) = self.players.get_mut(&player) {
            grid.snapshot_pending = true;
        }
    }

    pub(super) fn update(
        &mut self,
        now: u64,
        positions: impl Iterator<Item = (u16, i32, [f32; 2])>,
    ) -> Vec<(u16, Vec<u8>)> {
        for (player, bucket, [x, y]) in positions {
            if let (Some(xs), Some(ys)) = (sector_range(x), sector_range(y)) {
                self.players.entry(player).or_default().pending = Some(Coverage { bucket, xs, ys });
            }
        }

        let mut updates = Vec::new();
        for (&player, grid) in &mut self.players {
            let next = grid.pending.take();
            if grid.coverage == next {
                continue;
            }
            if grid.coverage.as_ref().map(|area| area.bucket)
                != next.as_ref().map(|area| area.bucket)
            {
                grid.clear(&mut self.sectors);
                grid.snapshot_pending = true;
            }
            grid.coverage = next;
            if let Some(area) = &grid.coverage {
                grid.waiting.retain(|&tile, _| area.contains(tile));
                for (index, tile) in grid.entries.iter_mut().enumerate() {
                    if let Some(old) = *tile
                        && !area.contains(old)
                    {
                        self.sectors.remove(&(area.bucket, old));
                        *tile = None;
                        if !grid.snapshot_pending {
                            updates.push((player, packet(index * ENTRY_BYTES, &NO_OWNER)));
                        }
                    }
                }
            }
        }

        for (&player, grid) in &mut self.players {
            let Some(area) = &grid.coverage else {
                continue;
            };
            for tile in area.tiles() {
                let sector = (area.bucket, tile);
                if self.sectors.contains_key(&sector) {
                    grid.waiting.remove(&tile);
                    continue;
                }
                let ready = grid
                    .waiting
                    .entry(tile)
                    .or_insert(now.saturating_add(ACQUIRE_DELAY_MS));
                if now < *ready {
                    continue;
                }
                let Some(index) = grid.entries.iter().position(Option::is_none) else {
                    break;
                };
                grid.entries[index] = Some(tile);
                self.sectors.insert(sector, player);
                grid.waiting.remove(&tile);
                if !grid.snapshot_pending {
                    updates.push((
                        player,
                        packet(index * ENTRY_BYTES, &wire_entry(Some(tile), player)),
                    ));
                }
            }
        }

        for (&player, grid) in &mut self.players {
            if std::mem::take(&mut grid.snapshot_pending) {
                updates.push((player, grid.snapshot(player)));
            }
        }
        updates
    }
}

fn sector_range(position: f32) -> Option<RangeInclusive<u8>> {
    if !position.is_finite() {
        return None;
    }
    let relative = |offset: f32| sector_coordinate(position + offset);
    if relative(-299.0) >= 256.0 {
        return None;
    }
    Some(relative(-299.0) as u8..=relative(299.0) as u8)
}

pub(super) fn sector_coordinate(position: f32) -> f32 {
    ((position + 8192.0) / 150.0).max(0.0)
}

fn wire_entry(tile: Option<Tile>, player: u16) -> [u8; ENTRY_BYTES] {
    tile.map_or(NO_OWNER, |(x, y)| {
        let [lo, hi] = player.to_le_bytes();
        [x, y, lo, hi]
    })
}

fn packet(offset: usize, entries: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8 + entries.len());
    packet.extend_from_slice(&(offset as u32).to_le_bytes());
    packet.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    packet.extend_from_slice(entries);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_after_the_cooldown_and_keeps_offsets_of_unchanged_sectors() {
        let mut population = Population::default();
        let origin = [195.17, -933.77];
        let moved = [345.17, -933.77];
        let positions = || [(1, 0, origin), (2, 0, origin)].into_iter();
        let empty = packet(0, [NO_OWNER; ENTRIES].as_flattened());
        assert_eq!(
            population.update(0, positions()),
            [(1, empty.clone()), (2, empty)]
        );
        assert!(population.update(99, positions()).is_empty());
        let acquired = population.update(100, positions());
        assert_eq!(acquired.len(), 25);
        assert_eq!(acquired[0], (1, packet(0, &[53, 46, 1, 0])));
        assert_eq!(acquired[5], (1, packet(20, &[54, 46, 1, 0])));
        assert!(population.update(101, positions()).is_empty());
        population.remove(2);
        let released = population.update(102, [(1, 0, moved)].into_iter());
        assert_eq!(
            released,
            (0..5)
                .map(|index| (1, packet(index * ENTRY_BYTES, &NO_OWNER)))
                .collect::<Vec<_>>()
        );
        assert!(
            population
                .update(201, [(1, 0, moved)].into_iter())
                .is_empty()
        );
        let acquired = population.update(202, [(1, 0, moved)].into_iter());
        assert_eq!(acquired.len(), 5);
        assert_eq!(acquired[0], (1, packet(0, &[58, 46, 1, 0])));
        population.resend_snapshot(1);
        let (_, full) = population
            .update(203, [(1, 0, moved)].into_iter())
            .pop()
            .unwrap();
        assert_eq!(&full[..8], &[0, 0, 0, 0, 128, 0, 0, 0]);
        assert_eq!(&full[8..12], &[58, 46, 1, 0]);
        assert_eq!(&full[28..32], &[54, 46, 1, 0]);
    }

    #[test]
    fn moving_and_disconnecting_releases_sectors_to_remaining_peers() {
        let mut population = Population::default();
        let point = [195.17, -933.77];
        let positions = || [(1, 0, point), (2, 0, point)].into_iter();
        population.update(0, positions());
        population.update(100, positions());
        let regrouped = || [(1, 7, point), (2, 0, point)].into_iter();
        let reset = population.update(101, regrouped());
        assert_eq!(reset, [(1, packet(0, [NO_OWNER; ENTRIES].as_flattened()))]);
        assert!(population.update(200, regrouped()).is_empty());
        let acquired = population.update(201, regrouped());
        assert_eq!(acquired.len(), 50);
        assert_eq!(acquired[0], (1, packet(0, &[53, 46, 1, 0])));
        assert_eq!(acquired[25], (2, packet(0, &[53, 46, 2, 0])));
        population.remove(1);
        assert!(
            population
                .update(202, [(2, 0, point)].into_iter())
                .is_empty()
        );
        assert!(population.sectors.keys().all(|(bucket, _)| *bucket == 0));
    }

    #[test]
    fn coverage_expires_when_focus_is_missing_or_invalid() {
        let mut population = Population::default();
        let point = [195.17, -933.77];
        let both = || [(2, 0, point), (1, 0, point)].into_iter();
        population.update(0, both());
        population.update(100, both());
        assert_eq!(population.owned_tiles(1, 0).count(), 25);
        let remaining = || [(2, 0, point)].into_iter();
        let empty = packet(0, [NO_OWNER; ENTRIES].as_flattened());
        assert_eq!(population.update(101, remaining()), [(1, empty.clone())]);
        assert!(population.sectors.is_empty());
        assert!(population.update(200, remaining()).is_empty());
        assert_eq!(population.update(201, remaining()).len(), 25);
        assert_eq!(population.owned_tiles(2, 0).count(), 25);
        let invalid = [(2, 0, [f32::NAN, 0.0])];
        assert_eq!(population.update(202, invalid.into_iter()), [(2, empty)]);
        assert!(population.sectors.is_empty());
    }

    #[test]
    fn grid_coordinates_are_clipped_at_valid_edges() {
        assert_eq!(sector_range(f32::NAN), None);
        assert_eq!(sector_range(32_000.0), None);
        assert_eq!(sector_range(30_148.0), Some(253..=255));
        assert_eq!(sector_range(-8192.0), Some(0..=1));
    }
}
