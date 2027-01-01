pub(in crate::server) mod ingress;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Bound,
    sync::Arc,
};

const MAX_KEYS_PER_BAG: usize = 4096;
const MAX_KEY: usize = 1024;
const MAX_VALUE: usize = 8 * 1024 * 1024;
const MAX_DATA: usize = 256 * 1024 * 1024;
const MAX_UPDATES: usize = 32;
const MAX_CHANGES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BagId {
    Global,
    Player(u16),
    Entity(u16),
}

impl BagId {
    pub(super) fn parse(name: &[u8]) -> Option<Self> {
        if name == b"global" {
            return Some(Self::Global);
        }
        let name = std::str::from_utf8(name).ok()?;
        let (kind, id) = name.split_once(':')?;
        let id = id.parse::<u16>().ok()?;
        match kind {
            "player" => Some(Self::Player(id)),
            "entity" => Some(Self::Entity(id)),
            _ => None,
        }
    }

    pub(super) fn name(self) -> String {
        match self {
            Self::Global => "global".to_owned(),
            Self::Player(id) => format!("player:{id}"),
            Self::Entity(id) => format!("entity:{id}"),
        }
    }
}

type Key = Arc<[u8]>;

#[derive(Default)]
pub(super) struct Bags {
    entries: BTreeMap<BagId, Bag>,
    bytes: usize,
    revision: u64,
    changes: VecDeque<(BagId, Key)>,
    deletions: BTreeSet<(BagId, Key)>,
}

struct Bag {
    created: u64,
    values: BTreeMap<Key, Entry>,
}

struct Entry {
    local: Vec<u8>,
    created: u64,
    written: u64,
    replicated: Option<(u64, Vec<u8>)>,
}

impl Entry {
    fn stored_bytes(&self, key: &[u8]) -> usize {
        key.len() + self.local.len() + self.replicated.as_ref().map_or(0, |(_, data)| data.len())
    }

    fn replicated_revision(&self) -> u64 {
        self.replicated
            .as_ref()
            .map_or(0, |(revision, _)| *revision)
    }

    fn unseen_value(&self, joined: u64) -> Option<&[u8]> {
        let replicated = self.replicated.as_ref().map(|(_, data)| data.as_slice());
        if self.written <= joined {
            Some(&self.local)
        } else {
            replicated.or_else(|| (self.created <= joined).then_some(self.local.as_slice()))
        }
    }
}

#[derive(Default)]
struct KnownKeys(Vec<(Key, u64)>);

impl KnownKeys {
    fn position(&self, key: &[u8]) -> Result<usize, usize> {
        self.0.binary_search_by(|(known, _)| (**known).cmp(key))
    }

    fn get(&self, key: &[u8]) -> Option<u64> {
        self.position(key).ok().map(|index| self.0[index].1)
    }

    fn insert(&mut self, key: Key, revision: u64) {
        match self.position(&key) {
            Ok(index) => self.0[index].1 = revision,
            Err(index) => {
                if self.0.len() == self.0.capacity() {
                    self.0.reserve_exact((self.0.len() / 4).max(1));
                }
                self.0.insert(index, (key, revision));
            }
        }
    }

    fn remove(&mut self, key: &[u8]) {
        if let Ok(index) = self.position(key) {
            self.0.remove(index);
        }
    }
}

struct VisibleBag {
    id: BagId,
    joined: u64,
    settled: bool,
}

#[derive(Default)]
pub(in crate::server) struct SentBags {
    known: BTreeMap<BagId, KnownKeys>,
    visible: Vec<VisibleBag>,
    seen: Option<u64>,
    checked: u64,
    revision: Option<u64>,
    cursor: Option<(BagId, Key)>,
    player_revision_limit: u64,
    outstanding: usize,
}

impl SentBags {
    fn joined(&self, id: BagId) -> u64 {
        self.visible
            .binary_search_by_key(&id, |bag| bag.id)
            .map_or(0, |index| self.visible[index].joined)
    }

    fn update(&mut self, id: BagId, key: &Key, entry: &Entry) -> Option<BagUpdate> {
        let revision = entry.replicated_revision();
        let mut joined = self.joined(id);
        if matches!(id, BagId::Player(_)) {
            if revision > self.player_revision_limit {
                if let Some(keys) = self.known.get_mut(&id) {
                    keys.remove(key);
                }
                return None;
            }
            joined = joined.min(self.player_revision_limit);
        }
        let previous = self.known.get(&id).and_then(|bag| bag.get(key));
        let data = match previous {
            Some(known) => entry
                .replicated
                .as_ref()
                .filter(|(revision, _)| *revision > known)
                .map(|(_, data)| data.as_slice())?,
            None => entry.unseen_value(joined).filter(|data| *data != [0xc0])?,
        };
        let name = id.name();
        let mut payload = Vec::with_capacity(name.len() + key.len() + data.len() + 6);
        payload.extend_from_slice(&((name.len() + 1) as u16).to_be_bytes());
        payload.extend_from_slice(name.as_bytes());
        payload.push(0);
        payload.extend_from_slice(&((key.len() + 1) as u16).to_be_bytes());
        payload.extend_from_slice(key);
        payload.push(0);
        payload.extend_from_slice(data);
        Some(BagUpdate {
            id,
            key: Arc::clone(key),
            revision,
            deleted: data == [0xc0],
            payload,
        })
    }
}

pub(in crate::server) struct BagUpdate {
    id: BagId,
    key: Key,
    revision: u64,
    deleted: bool,
    pub(in crate::server) payload: Vec<u8>,
}

impl BagUpdate {
    pub(in crate::server) fn mark_sent(self, sent: &mut SentBags) {
        sent.outstanding -= 1;
        if self.deleted {
            if let Some(bag) = sent.known.get_mut(&self.id) {
                bag.remove(&self.key);
                if bag.0.is_empty() {
                    sent.known.remove(&self.id);
                }
            }
        } else {
            sent.known
                .entry(self.id)
                .or_default()
                .insert(self.key, self.revision);
        }
    }
}

impl Bags {
    pub(super) fn valid_write(key: &[u8], data: &[u8]) -> bool {
        !key.is_empty()
            && key.len() <= MAX_KEY
            && !key.contains(&0)
            && !data.is_empty()
            && data.len() <= MAX_VALUE
    }

    pub(super) fn get(&self, id: BagId, key: &[u8]) -> Option<&[u8]> {
        self.entries
            .get(&id)?
            .values
            .get(key)
            .map(|entry| entry.local.as_slice())
    }

    fn key_count(&self, id: BagId) -> usize {
        self.entries.get(&id).map_or(0, |bag| bag.values.len())
    }

    pub(super) fn keys(&self, id: BagId) -> Vec<Vec<u8>> {
        self.entries
            .get(&id)
            .into_iter()
            .flat_map(|bag| &bag.values)
            .filter(|(_, entry)| entry.local != [0xc0])
            .map(|(key, _)| key.to_vec())
            .collect()
    }

    pub(super) fn set(&mut self, id: BagId, key: &[u8], data: &[u8], replicate: bool) -> bool {
        if !Self::valid_write(key, data) {
            return false;
        }
        let deleting = data == [0xc0];
        let existing = self.entries.get(&id).and_then(|bag| bag.values.get(key));
        let present = existing.is_some_and(|entry| entry.local != [0xc0]);
        if existing.is_some_and(|entry| entry.local == data) || (deleting && !present) {
            return true;
        }
        let deletion_pending = existing
            .and_then(|entry| entry.replicated.as_ref())
            .is_some_and(|(_, data)| data == &[0xc0]);
        let key: Key = key.into();
        if deleting && !replicate && !deletion_pending {
            self.remove_key(id, &key);
            self.record_change(id, &key);
            return true;
        }
        if existing.is_none() && self.key_count(id) >= MAX_KEYS_PER_BAG {
            return false;
        }
        let old_local = existing.map_or(0, |entry| entry.local.len());
        let old_replicated = existing
            .and_then(|entry| entry.replicated.as_ref())
            .map_or(0, |(_, data)| data.len());
        let new_key_bytes = if existing.is_none() { key.len() } else { 0 };
        let bytes = self.bytes - old_local + data.len() + new_key_bytes;
        let bytes = if replicate {
            bytes - old_replicated + data.len()
        } else {
            bytes
        };
        if bytes > MAX_DATA {
            return false;
        }
        self.bytes = bytes;
        let bag = self.entries.entry(id).or_insert_with(|| Bag {
            created: self.revision + 1,
            values: BTreeMap::new(),
        });
        let key = bag
            .values
            .get_key_value(&key)
            .map_or(key, |(known, _)| Arc::clone(known));
        self.record_change(id, &key);
        let revision = self.revision;
        let entry = self
            .entries
            .get_mut(&id)
            .expect("bag of the written key")
            .values
            .entry(Arc::clone(&key))
            .or_insert_with(|| Entry {
                local: Vec::new(),
                created: revision,
                written: revision,
                replicated: None,
            });
        if !present {
            entry.created = revision;
        }
        entry.written = revision;
        entry.local = data.to_vec();
        if replicate {
            entry.replicated = Some((revision, data.to_vec()));
            if deleting {
                self.deletions.insert((id, key));
            } else {
                self.deletions.remove(&(id, key));
            }
        }
        true
    }

    fn record_change(&mut self, id: BagId, key: &Key) {
        self.revision += 1;
        if self.changes.len() == MAX_CHANGES {
            self.changes.pop_front();
        }
        self.changes.push_back((id, Arc::clone(key)));
    }

    fn remove_key(&mut self, id: BagId, key: &[u8]) {
        let Some(bag) = self.entries.get_mut(&id) else {
            return;
        };
        if let Some(entry) = bag.values.remove(key) {
            self.bytes -= entry.stored_bytes(key);
        }
        if bag.values.is_empty() {
            self.entries.remove(&id);
        }
    }

    pub(super) fn detach(&mut self, id: BagId) -> Self {
        let Some(bag) = self.entries.remove(&id) else {
            return Self::default();
        };
        self.deletions.retain(|(deleted, _)| *deleted != id);
        let bytes = bag
            .values
            .iter()
            .map(|(key, entry)| entry.stored_bytes(key))
            .sum();
        Self {
            bytes,
            entries: BTreeMap::from([(id, bag)]),
            ..Self::default()
        }
    }

    pub(super) fn release(&mut self, detached: &Self) {
        self.bytes -= detached.bytes;
    }

    pub(super) fn remove(&mut self, id: BagId) {
        let detached = self.detach(id);
        self.release(&detached);
    }

    pub(super) fn reap_deletions<'a>(&mut self, recipients: impl Iterator<Item = &'a SentBags>) {
        if self.deletions.is_empty() {
            return;
        }
        let recipients: Vec<_> = recipients.collect();
        let finished: Vec<_> = self
            .deletions
            .extract_if(.., |(id, key)| {
                let revision = self
                    .entries
                    .get(id)
                    .and_then(|bag| bag.values.get(key))
                    .map_or(0, Entry::replicated_revision);
                !recipients.iter().any(|sent| {
                    sent.known
                        .get(id)
                        .and_then(|bag| bag.get(key))
                        .is_some_and(|known| known < revision)
                })
            })
            .collect();
        for (id, key) in finished {
            let Some(entry) = self
                .entries
                .get_mut(&id)
                .and_then(|bag| bag.values.get_mut(&key))
            else {
                continue;
            };
            if entry.local == [0xc0] {
                self.remove_key(id, &key);
            } else if let Some((_, data)) = entry.replicated.take() {
                self.bytes -= data.len();
            }
            self.record_change(id, &key);
        }
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn contains(&self, id: BagId) -> bool {
        self.entries.contains_key(&id)
    }

    pub(super) fn only_global(&self) -> bool {
        self.entries
            .last_key_value()
            .is_none_or(|(&id, _)| id == BagId::Global)
    }

    pub(super) fn players(&self) -> impl Iterator<Item = u16> + '_ {
        self.entries
            .range(BagId::Player(0)..=BagId::Player(u16::MAX))
            .filter_map(|(id, _)| match id {
                BagId::Player(player) => Some(*player),
                _ => None,
            })
    }

    #[cfg(test)]
    pub(super) fn updates(
        &self,
        sent: &mut SentBags,
        player_revision_limit: u64,
        visible: impl Fn(BagId) -> bool,
    ) -> Vec<BagUpdate> {
        let scope: Vec<_> = self
            .entries
            .keys()
            .copied()
            .filter(|id| visible(*id))
            .collect();
        self.updates_in(sent, player_revision_limit, &scope)
    }

    pub(super) fn updates_in(
        &self,
        sent: &mut SentBags,
        player_revision_limit: u64,
        scope: &[BagId],
    ) -> Vec<BagUpdate> {
        let same_scope = scope.iter().eq(sent.visible.iter().map(|bag| &bag.id));
        if !same_scope {
            let mut previous = std::mem::take(&mut sent.visible).into_iter().peekable();
            let mut left = false;
            sent.visible.reserve(scope.len());
            for &id in scope {
                while previous.next_if(|bag| bag.id < id).is_some() {
                    left = true;
                }
                if let Some(bag) = previous.next_if(|bag| bag.id == id) {
                    sent.visible.push(bag);
                } else if let Some(bag) = self.entries.get(&id) {
                    let existed = sent.seen.filter(|seen| bag.created > *seen);
                    sent.visible.push(VisibleBag {
                        id,
                        joined: existed.unwrap_or(self.revision),
                        settled: false,
                    });
                }
            }
            if left || previous.next().is_some() {
                sent.known
                    .retain(|id, _| sent.visible.binary_search_by_key(id, |bag| bag.id).is_ok());
            }
        }
        let missed = (self.revision - sent.checked) as usize;
        if missed > self.changes.len() || player_revision_limit != sent.player_revision_limit {
            for bag in &mut sent.visible {
                bag.settled = false;
            }
            for (id, keys) in &mut sent.known {
                if let Some(bag) = self.entries.get(id) {
                    keys.0.retain(|(key, _)| bag.values.contains_key(key));
                }
            }
        } else {
            for (id, key) in self.changes.iter().rev().take(missed) {
                let Ok(index) = sent.visible.binary_search_by_key(id, |bag| bag.id) else {
                    continue;
                };
                sent.visible[index].settled = false;
                if let Some(keys) = sent.known.get_mut(id)
                    && let Some(bag) = self.entries.get(id)
                    && !bag.values.contains_key(key)
                {
                    keys.remove(key);
                }
            }
        }
        sent.checked = self.revision;
        sent.seen = Some(self.revision);
        let delta = sent
            .revision
            .and_then(|revision| self.revision.checked_sub(revision))
            .filter(|&count| {
                count <= self.changes.len() as u64
                    && same_scope
                    && player_revision_limit == sent.player_revision_limit
                    && sent.outstanding == 0
            });
        sent.player_revision_limit = player_revision_limit;
        let mut updates = Vec::new();
        if let Some(count) = delta {
            let changed: BTreeSet<_> = self.changes.iter().rev().take(count as usize).collect();
            for (id, key) in changed {
                if scope.binary_search(id).is_err() {
                    continue;
                }
                if let Some(entry) = self.entries.get(id).and_then(|bag| bag.values.get(key)) {
                    updates.extend(sent.update(*id, key, entry));
                } else if let Some(keys) = sent.known.get_mut(id) {
                    keys.remove(key);
                }
                if updates.len() == MAX_UPDATES {
                    break;
                }
            }
        } else {
            let scope: Vec<_> = sent
                .visible
                .iter()
                .filter(|bag| !bag.settled)
                .map(|bag| bag.id)
                .collect();
            let bag = |id: &BagId| Some((*id, self.entries.get(id)?));
            let cursor = sent.cursor.take();
            let (first, resume) = cursor
                .as_ref()
                .map_or((BagId::Global, None), |(id, key)| (*id, Some(key)));
            let from = scope.partition_point(|id| *id < first);
            let until = scope.partition_point(|id| *id <= first);
            let after = scope[from..].iter().filter_map(bag).flat_map(|(id, bag)| {
                let start = match resume {
                    Some(key) if id == first => Bound::Excluded(key),
                    _ => Bound::Unbounded,
                };
                bag.values
                    .range::<Key, _>((start, Bound::Unbounded))
                    .map(move |(key, entry)| (id, key, entry))
            });
            let before = resume.into_iter().flat_map(|last| {
                scope[..until]
                    .iter()
                    .filter_map(bag)
                    .flat_map(move |(id, bag)| {
                        let end = if id == first {
                            Bound::Included(last)
                        } else {
                            Bound::Unbounded
                        };
                        bag.values
                            .range::<Key, _>((Bound::Unbounded, end))
                            .map(move |(key, entry)| (id, key, entry))
                    })
            });
            for (id, key, entry) in after.chain(before) {
                updates.extend(sent.update(id, key, entry));
                if updates.len() == MAX_UPDATES {
                    break;
                }
            }
            if updates.len() < MAX_UPDATES {
                let sending: BTreeSet<_> = updates.iter().map(|update| update.id).collect();
                for bag in sent.visible.iter_mut().filter(|bag| !bag.settled) {
                    bag.settled = !sending.contains(&bag.id);
                }
            }
        }
        sent.outstanding = updates.len();
        if updates.len() < MAX_UPDATES {
            sent.revision = Some(self.revision);
        } else {
            sent.revision = None;
            sent.cursor = updates
                .last()
                .map(|update: &BagUpdate| (update.id, Arc::clone(&update.key)));
        }
        updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total_keys(bags: &Bags) -> usize {
        bags.entries.values().map(|bag| bag.values.len()).sum()
    }

    #[test]
    fn two_hundred_entities_with_thirty_keys_fit() {
        let mut bags = Bags::default();
        let mut refused = 0;
        for entity in 1..=200 {
            for key in 1..=30 {
                refused += u32::from(!bags.set(BagId::Entity(entity), &[key], &[1], true));
            }
        }
        assert_eq!(refused, 0, "of 6000 writes were refused");
    }

    #[test]
    fn one_players_keys_do_not_block_other_bags() {
        let mut bags = Bags::default();
        for key in 1..=5000_u32 {
            bags.set(BagId::Player(1), format!("k{key}").as_bytes(), &[1], true);
        }
        assert!(bags.set(BagId::Global, b"weather", &[1], true));
    }

    #[test]
    fn key_bytes_share_the_data_limit_across_bags_until_released() {
        let mut bags = Bags {
            bytes: MAX_DATA - 8,
            ..Bags::default()
        };
        let player = BagId::Player(1);
        assert!(bags.set(player, b"rank", &[1], true));
        assert!(!bags.set(BagId::Global, b"job", &[1], true));
        assert!(bags.set(player, b"rank", &[2], true));
        assert!(bags.set(BagId::Global, b"x", &[3], false));
        let dropped = bags.detach(player);
        assert!(!bags.set(BagId::Global, b"job", &[1], true));
        bags.release(&dropped);
        assert!(bags.set(BagId::Global, b"job", &[1], true));
        bags.remove(BagId::Global);
        assert_eq!(bags.bytes, MAX_DATA - 8);
    }

    #[test]
    fn fixed_slot_initial_delivery_does_not_pin_deleted_player_keys() {
        let mut bags = Bags::default();
        let mut sent = SentBags::default();
        let id = BagId::Player(1);
        assert!(bags.set(id, b"temporary", &[1], true));
        let initial = bags.revision();
        bags.updates(&mut sent, initial, |_| true)
            .pop()
            .unwrap()
            .mark_sent(&mut sent);
        assert!(bags.set(id, b"temporary", &[0xc0], true));
        assert!(bags.updates(&mut sent, initial, |_| true).is_empty());
        bags.reap_deletions([&sent].into_iter());
        assert_eq!(total_keys(&bags), 0);
        assert_eq!(bags.bytes, 0);
    }

    #[test]
    fn deltas_retry_unsent_keys_in_order_and_rebuild_after_scope_changes() {
        let mut bags = Bags::default();
        let mut sent = SentBags::default();
        let id = BagId::Entity(12);
        for key in 1..=70 {
            assert!(bags.set(id, &[key], &[1], true));
        }
        for expected in [32, 32, 6] {
            let batch = bags.updates(&mut sent, u64::MAX, |_| true);
            assert_eq!(batch.len(), expected);
            for update in batch {
                update.mark_sent(&mut sent);
            }
        }
        for (key, value) in [(7, 2), (3, 2), (7, 3)] {
            assert!(bags.set(id, &[key], &[value], true));
        }
        let mut batch = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(batch.len(), 2);
        assert_eq!(*batch[0].key, [3]);
        let last = batch.pop().unwrap();
        assert_eq!(*last.key, [7]);
        assert_eq!(last.payload.last(), Some(&3));
        last.mark_sent(&mut sent);
        let mut retry = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(retry.len(), 1);
        assert_eq!(*retry[0].key, [3]);
        retry.pop().unwrap().mark_sent(&mut sent);
        assert!(bags.updates(&mut sent, u64::MAX, |_| true).is_empty());
        assert!(bags.set(id, &[1], &[0xc0], true));
        for value in 2..=40 {
            assert!(bags.set(id, &[4], &[value], true));
        }
        let delta = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(delta.len(), 2);
        assert!(delta[0].deleted);
        assert_eq!(*delta[1].key, [4]);
        assert!(bags.updates(&mut sent, u64::MAX, |_| false).is_empty());
        let joined = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(joined.len(), MAX_UPDATES);
        assert_eq!(*joined[0].key, [2]);
    }

    #[test]
    fn tracks_deletion_delivery_under_continuous_full_batches() {
        let mut bags = Bags::default();
        let id = BagId::Global;
        let mut recipients = [SentBags::default(), SentBags::default()];
        for key in 1..=33 {
            assert!(bags.set(id, &[key], &[1], true));
        }
        for sent in &mut recipients {
            for expected in [32, 1] {
                let batch = bags.updates(sent, u64::MAX, |_| true);
                assert_eq!(batch.len(), expected);
                for update in batch {
                    update.mark_sent(sent);
                }
            }
            assert_eq!(sent.known[&id].0.len(), 33);
        }
        assert!(bags.set(id, &[33], &[0xc0], true));
        let mut delivered = [None; 2];
        for round in 1..=65 {
            if round <= 64 {
                for key in 1..=32 {
                    assert!(bags.set(id, &[key], &[round + 1], true));
                }
            }
            for index in 0..recipients.len() {
                let sent = &mut recipients[index];
                let batch = bags.updates(sent, u64::MAX, |_| true);
                if round <= 64 {
                    assert_eq!(batch.len(), 32);
                }
                for update in batch {
                    if update.deleted {
                        assert_eq!(*update.key, [33]);
                        assert_eq!(update.payload.last(), Some(&0xc0));
                        assert!(delivered[index].replace(round).is_none());
                    } else {
                        assert_eq!(update.payload.last(), Some(&(round.min(64) + 1)));
                    }
                    update.mark_sent(sent);
                }
                assert_eq!(
                    sent.known[&id].get(&[33]).is_some(),
                    delivered[index].is_none()
                );
                bags.reap_deletions(recipients.iter());
                assert_eq!(bags.deletions.len(), usize::from(delivered.contains(&None)));
            }
            if round == 64 {
                println!(
                    "after 64 rounds: delivered={delivered:?} pending={}",
                    bags.deletions.len()
                );
            }
        }
        println!(
            "after drain: delivered={delivered:?} pending={}",
            bags.deletions.len()
        );
        assert_eq!(delivered, [Some(2); 2]);
        assert_eq!(total_keys(&bags), 32);
        for sent in &mut recipients {
            assert!(bags.updates(sent, u64::MAX, |_| true).is_empty());
        }
    }

    #[test]
    fn reclaims_replicated_deletions_after_the_last_recipient_is_updated() {
        let mut bags = Bags::default();
        let mut first = SentBags::default();
        let mut second = SentBags::default();
        let mut fresh = SentBags::default();
        for index in 0..=MAX_KEYS_PER_BAG {
            let key = format!("temporary-{index}");
            let key = key.as_bytes();
            assert!(bags.set(BagId::Global, key, &[0xc3], true));
            for sent in [&mut first, &mut second] {
                let mut updates = bags.updates(sent, u64::MAX, |_| true);
                assert_eq!(updates.len(), 1);
                updates.pop().unwrap().mark_sent(sent);
            }
            assert!(bags.set(BagId::Global, key, &[0xc0], true));
            assert!(bags.updates(&mut fresh, u64::MAX, |_| true).is_empty());
            let update = bags.updates(&mut first, u64::MAX, |_| true).pop().unwrap();
            assert_eq!(update.payload.last(), Some(&0xc0));
            update.mark_sent(&mut first);
            bags.reap_deletions([&first, &second].into_iter());
            assert_eq!(total_keys(&bags), 1);
            let update = bags.updates(&mut second, u64::MAX, |_| true).pop().unwrap();
            assert_eq!(update.payload.last(), Some(&0xc0));
            update.mark_sent(&mut second);
            bags.reap_deletions([&first, &second].into_iter());
            assert_eq!(total_keys(&bags), 0);
            assert_eq!(bags.bytes, 0);
        }
    }

    #[test]
    fn deleting_missing_and_local_keys_does_not_consume_state_bag_capacity() {
        let mut bags = Bags::default();
        for index in 0..=MAX_KEYS_PER_BAG {
            let key = format!("temporary-{index}");
            let key = key.as_bytes();
            assert!(bags.set(BagId::Global, key, &[0xc0], true));
            assert!(bags.set(BagId::Global, key, &[0xc3], false));
            assert!(bags.set(BagId::Global, key, &[0xc0], false));
        }
        assert!(bags.keys(BagId::Global).is_empty());
        assert_eq!(total_keys(&bags), 0);
        assert_eq!(bags.bytes, 0);
        assert!(
            bags.updates(&mut SentBags::default(), u64::MAX, |_| true)
                .is_empty()
        );
        assert!(bags.set(BagId::Global, b"still-available", &[0xc3], true));
    }

    fn deliver(bags: &Bags, sent: &mut SentBags) -> Vec<(Vec<u8>, u8)> {
        bags.updates(sent, u64::MAX, |_| true)
            .into_iter()
            .map(|update| {
                let value = (update.key.to_vec(), *update.payload.last().unwrap());
                update.mark_sent(sent);
                value
            })
            .collect()
    }

    #[test]
    fn local_overwrites_reach_late_recipients_without_resending_the_same_value() {
        let mut bags = Bags::default();
        let mut existing = SentBags::default();
        let id = BagId::Global;
        let key = b"key".to_vec();
        assert!(deliver(&bags, &mut existing).is_empty());
        assert!(bags.set(id, b"hidden", &[9], false));
        assert!(deliver(&bags, &mut existing).is_empty());
        assert!(bags.set(id, &key, &[1], true));
        assert!(bags.set(id, &key, &[2], false));
        assert_eq!(deliver(&bags, &mut existing), [(key.clone(), 1)]);
        let mut late = SentBags::default();
        assert_eq!(
            deliver(&bags, &mut late),
            [(b"hidden".to_vec(), 9), (key.clone(), 2)]
        );
        assert!(bags.set(id, &key, &[2], true));
        for sent in [&mut existing, &mut late] {
            assert!(deliver(&bags, sent).is_empty());
        }
        assert!(bags.set(id, &key, &[1], true));
        for sent in [&mut existing, &mut late] {
            assert_eq!(deliver(&bags, sent), [(key.clone(), 1)]);
        }
        assert!(bags.set(id, &key, &[0xc0], false));
        assert!(deliver(&bags, &mut existing).is_empty());
        assert!(bags.set(id, &key, &[0xc0], true));
        for sent in [&mut existing, &mut late] {
            assert!(deliver(&bags, sent).is_empty());
        }
        assert!(bags.set(id, b"hidden", &[0xc0], true));
        assert!(deliver(&bags, &mut existing).is_empty());
        assert_eq!(deliver(&bags, &mut late), [(b"hidden".to_vec(), 0xc0)]);
        bags.reap_deletions([&existing, &late].into_iter());
        assert_eq!((total_keys(&bags), bags.bytes), (0, 0));
    }

    #[test]
    fn settled_bags_still_deliver_changes_made_while_others_come_into_view() {
        let mut bags = Bags::default();
        let mut sent = SentBags::default();
        let [near, far] = [BagId::Entity(1), BagId::Entity(2)];
        let mut next = |bags: &Bags, scope: &[BagId]| {
            bags.updates_in(&mut sent, u64::MAX, scope)
                .into_iter()
                .map(|update| {
                    let value = (update.id, *update.payload.last().unwrap());
                    update.mark_sent(&mut sent);
                    value
                })
                .collect::<Vec<_>>()
        };
        assert!(bags.set(near, b"fuel", &[1], true));
        assert!(bags.set(far, b"fuel", &[1], true));
        assert!(next(&bags, &[near]) == [(near, 1)]);
        assert!(next(&bags, &[]).is_empty());
        assert!(next(&bags, &[near]) == [(near, 1)]);
        assert!(next(&bags, &[near, far]) == [(far, 1)]);
        assert!(next(&bags, &[near]).is_empty());
        for (value, others) in [(2, 0), (3, MAX_CHANGES + 1)] {
            assert!(bags.set(near, b"fuel", &[value], true));
            for other in 0..others {
                assert!(bags.set(BagId::Global, b"time", &[(other % 2) as u8 + 1], true));
            }
            assert!(next(&bags, &[near, far]) == [(near, value), (far, 1)]);
            assert!(next(&bags, &[near]).is_empty());
        }
    }
}
