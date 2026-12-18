pub(in crate::server) mod ingress;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_KEYS: usize = 4096;
const MAX_KEY: usize = 1024;
const MAX_VALUE: usize = 16 * 1024;
const MAX_DATA: usize = 16 * 1024 * 1024;
const MAX_UPDATES: usize = 32;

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

#[derive(Default)]
pub(super) struct Bags {
    entries: BTreeMap<BagId, BTreeMap<Vec<u8>, Entry>>,
    keys: usize,
    bytes: usize,
    revision: u64,
    changes: VecDeque<(BagId, Vec<u8>)>,
    deletions: BTreeSet<(BagId, Vec<u8>)>,
}

struct Entry {
    local: Vec<u8>,
    replicated: Option<(u64, Vec<u8>)>,
}

#[derive(Default)]
pub(in crate::server) struct SentBags {
    known: BTreeMap<BagId, BTreeMap<Vec<u8>, u64>>,
    visible: Vec<BagId>,
    revision: Option<u64>,
    player_revision_limit: u64,
    outstanding: usize,
}

impl SentBags {
    fn update(&mut self, id: BagId, key: &[u8], entry: &Entry) -> Option<BagUpdate> {
        let (revision, data) = entry.replicated.as_ref()?;
        if matches!(id, BagId::Player(_)) && *revision > self.player_revision_limit {
            if let Some(keys) = self.known.get_mut(&id) {
                keys.remove(key);
            }
            return None;
        }
        let previous = self.known.get(&id).and_then(|bag| bag.get(key));
        let deleted = data == &[0xc0];
        if previous == Some(revision) || (deleted && previous.is_none()) {
            return None;
        }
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
            key: key.to_vec(),
            revision: *revision,
            deleted,
            payload,
        })
    }
}

pub(in crate::server) struct BagUpdate {
    id: BagId,
    key: Vec<u8>,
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
                if bag.is_empty() {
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
            .get(key)
            .map(|entry| entry.local.as_slice())
    }

    pub(super) fn keys(&self, id: BagId) -> Vec<Vec<u8>> {
        self.entries
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|(_, entry)| entry.local != [0xc0])
            .map(|(key, _)| key.clone())
            .collect()
    }

    pub(super) fn set(&mut self, id: BagId, key: &[u8], data: &[u8], replicate: bool) -> bool {
        if !Self::valid_write(key, data) {
            return false;
        }
        let existing = self.entries.get(&id).and_then(|bag| bag.get(key));
        if data == [0xc0] {
            let Some(entry) = existing else {
                return true;
            };
            if entry.replicated.is_none() {
                let bytes = entry.local.len();
                let bag = self.entries.get_mut(&id).expect("existing state bag entry");
                bag.remove(key);
                if bag.is_empty() {
                    self.entries.remove(&id);
                }
                self.keys -= 1;
                self.bytes -= bytes;
                return true;
            }
        }
        if existing.is_none() && self.keys >= MAX_KEYS {
            return false;
        }
        let old_local = existing.map_or(0, |entry| entry.local.len());
        let old_replicated = existing
            .and_then(|entry| entry.replicated.as_ref())
            .map_or(0, |(_, data)| data.len());
        let bytes = self.bytes - old_local + data.len();
        let bytes = if replicate {
            bytes - old_replicated + data.len()
        } else {
            bytes
        };
        if bytes > MAX_DATA {
            return false;
        }
        self.bytes = bytes;
        if existing.is_none() {
            self.keys += 1;
        }
        let bag = self.entries.entry(id).or_default();
        let entry = bag.entry(key.to_vec()).or_insert_with(|| Entry {
            local: Vec::new(),
            replicated: None,
        });
        if replicate
            && entry
                .replicated
                .as_ref()
                .is_none_or(|(_, previous)| previous != data)
        {
            self.revision += 1;
            if self.changes.len() == MAX_UPDATES {
                self.changes.pop_front();
            }
            self.changes.push_back((id, key.to_vec()));
            entry.replicated = Some((self.revision, data.to_vec()));
            if data == [0xc0] {
                self.deletions.insert((id, key.to_vec()));
            } else {
                self.deletions.remove(&(id, key.to_vec()));
            }
        }
        entry.local = data.to_vec();
        true
    }

    pub(super) fn detach(&mut self, id: BagId) -> Self {
        let Some(entries) = self.entries.remove(&id) else {
            return Self::default();
        };
        self.deletions.retain(|(bag, _)| *bag != id);
        let bytes = entries
            .values()
            .map(|entry| {
                entry.local.len() + entry.replicated.as_ref().map_or(0, |(_, data)| data.len())
            })
            .sum();
        Self {
            keys: entries.len(),
            bytes,
            entries: BTreeMap::from([(id, entries)]),
            ..Self::default()
        }
    }

    pub(super) fn release(&mut self, detached: &Self) {
        self.keys -= detached.keys;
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
        self.deletions.retain(|(id, key)| {
            if recipients
                .iter()
                .any(|sent| sent.known.get(id).is_some_and(|bag| bag.contains_key(key)))
            {
                return true;
            }
            if let Some(bag) = self.entries.get_mut(id)
                && let Some(entry) = bag.get_mut(key)
            {
                if let Some((_, data)) = entry.replicated.take() {
                    self.bytes -= data.len();
                }
                if entry.local == [0xc0] {
                    self.keys -= 1;
                    self.bytes -= entry.local.len();
                    bag.remove(key);
                    if bag.is_empty() {
                        self.entries.remove(id);
                    }
                }
            }
            false
        });
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn updates(
        &self,
        sent: &mut SentBags,
        player_revision_limit: u64,
        visible: impl Fn(BagId) -> bool,
    ) -> Vec<BagUpdate> {
        let scope = || self.entries.keys().copied().filter(|id| visible(*id));
        let same_scope = scope().eq(sent.visible.iter().copied());
        if !same_scope {
            sent.visible.clear();
            sent.visible.extend(scope());
            sent.known
                .retain(|id, _| sent.visible.binary_search(id).is_ok());
        }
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
                if visible(*id)
                    && let Some(entry) = self.entries.get(id).and_then(|bag| bag.get(key))
                    && let Some(update) = sent.update(*id, key, entry)
                {
                    updates.push(update);
                }
            }
        } else {
            'bags: for (&id, bag) in &self.entries {
                if !visible(id) {
                    continue;
                }
                for (key, entry) in bag {
                    if let Some(update) = sent.update(id, key, entry) {
                        updates.push(update);
                        if updates.len() == MAX_UPDATES {
                            break 'bags;
                        }
                    }
                }
            }
        }
        sent.outstanding = updates.len();
        sent.revision = (updates.len() < MAX_UPDATES).then_some(self.revision);
        updates
    }
}

#[test]
#[ignore = "release performance probe"]
fn p2_profile_clean_player_bags() {
    for count in [128u16, 256, 512, 1000] {
        let mut bags = Bags::default();
        let mut peers = Vec::new();
        for id in 1..=count {
            assert!(bags.set(BagId::Player(id), b"k", &[1], true));
        }
        for id in 1..=count {
            let mut sent = SentBags::default();
            let updates = bags.updates(&mut sent, u64::MAX, |key| key == BagId::Player(id));
            assert_eq!(updates.len(), 1);
            for update in updates {
                update.mark_sent(&mut sent);
            }
            peers.push(sent);
        }
        crate::performance::measure(&format!("clean_player_bags_{count}"), 21, |_| {
            let checks = std::cell::Cell::new(0);
            for (id, sent) in (1..=count).zip(&mut peers) {
                let updates = bags.updates(sent, u64::MAX, |key| {
                    checks.set(checks.get() + 1);
                    key == BagId::Player(id)
                });
                assert!(updates.is_empty());
            }
            checks.get()
        });
    }
}

#[test]
#[ignore = "release performance probe"]
fn p2_profile_state_bags() {
    let mut bags = Bags::default();
    let mut sent = SentBags::default();
    for index in 0..2048 {
        assert!(bags.set(BagId::Global, &index.to_string().into_bytes(), &[1], true));
    }
    loop {
        let batch = bags.updates(&mut sent, u64::MAX, |_| true);
        if batch.is_empty() {
            break;
        }
        for update in batch {
            update.mark_sent(&mut sent);
        }
    }
    crate::performance::measure("bag_delta", 201, |i| {
        let key = (i % 64).to_string();
        assert!(bags.set(BagId::Global, key.as_bytes(), &[2 + (i / 64) as u8], true));
        let mut batch = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(batch.len(), 1);
        let update = batch.pop().unwrap();
        let checksum = crc32fast::hash(&update.payload);
        update.mark_sent(&mut sent);
        checksum.into()
    });
    crate::performance::measure("bag_clean", 201, |_| {
        bags.updates(&mut sent, u64::MAX, |_| true).len() as u64
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(bags.keys, 0);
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
        assert_eq!(batch[0].key, [3]);
        let last = batch.pop().unwrap();
        assert_eq!(last.key, [7]);
        assert_eq!(last.payload.last(), Some(&3));
        last.mark_sent(&mut sent);
        let mut retry = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].key, [3]);
        retry.pop().unwrap().mark_sent(&mut sent);
        assert!(bags.updates(&mut sent, u64::MAX, |_| true).is_empty());
        assert!(bags.set(id, &[1], &[0xc0], true));
        for value in 2..=40 {
            assert!(bags.set(id, &[4], &[value], true));
        }
        let delta = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(delta.len(), 2);
        assert!(delta[0].deleted);
        assert_eq!(delta[1].key, [4]);
        assert!(bags.updates(&mut sent, u64::MAX, |_| false).is_empty());
        let joined = bags.updates(&mut sent, u64::MAX, |_| true);
        assert_eq!(joined.len(), MAX_UPDATES);
        assert_eq!(joined[0].key, [2]);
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
            assert_eq!(sent.known[&id].len(), 33);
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
                        assert_eq!(update.key, [33]);
                        assert_eq!(update.payload.last(), Some(&0xc0));
                        assert!(delivered[index].replace(round).is_none());
                    } else {
                        assert_eq!(update.payload.last(), Some(&(round.min(64) + 1)));
                    }
                    update.mark_sent(sent);
                }
                assert_eq!(
                    sent.known[&id].contains_key(&[33][..]),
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
        assert!(!delivered.contains(&None));
        assert_eq!(bags.keys, 32);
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
        for index in 0..=MAX_KEYS {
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
            assert_eq!(bags.keys, 1);
            let update = bags.updates(&mut second, u64::MAX, |_| true).pop().unwrap();
            assert_eq!(update.payload.last(), Some(&0xc0));
            update.mark_sent(&mut second);
            bags.reap_deletions([&first, &second].into_iter());
            assert_eq!(bags.keys, 0);
            assert_eq!(bags.bytes, 0);
        }
    }

    #[test]
    fn deleting_missing_and_local_keys_does_not_consume_state_bag_capacity() {
        let mut bags = Bags::default();
        for index in 0..=MAX_KEYS {
            let key = format!("temporary-{index}");
            let key = key.as_bytes();
            assert!(bags.set(BagId::Global, key, &[0xc0], true));
            assert!(bags.set(BagId::Global, key, &[0xc3], false));
            assert!(bags.set(BagId::Global, key, &[0xc0], false));
        }
        assert!(bags.keys(BagId::Global).is_empty());
        assert_eq!(bags.keys, 0);
        assert_eq!(bags.bytes, 0);
        assert!(
            bags.updates(&mut SentBags::default(), u64::MAX, |_| true)
                .is_empty()
        );
        assert!(bags.set(BagId::Global, b"still-available", &[0xc3], true));
    }
}
