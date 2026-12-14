pub(in crate::server) mod ingress;

use std::collections::{BTreeMap, BTreeSet};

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
    deletions: BTreeSet<(BagId, Vec<u8>)>,
}

struct Entry {
    local: Vec<u8>,
    replicated: Option<(u64, Vec<u8>)>,
}

#[derive(Default)]
pub(in crate::server) struct SentBags(BTreeMap<BagId, BTreeMap<Vec<u8>, u64>>);

pub(in crate::server) struct BagUpdate {
    id: BagId,
    key: Vec<u8>,
    revision: u64,
    deleted: bool,
    pub(in crate::server) payload: Vec<u8>,
}

impl BagUpdate {
    pub(in crate::server) fn mark_sent(self, sent: &mut SentBags) {
        if self.deleted {
            if let Some(bag) = sent.0.get_mut(&self.id) {
                bag.remove(&self.key);
                if bag.is_empty() {
                    sent.0.remove(&self.id);
                }
            }
        } else {
            sent.0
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
                .any(|sent| sent.0.get(id).is_some_and(|bag| bag.contains_key(key)))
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
        sent.0
            .retain(|id, _| visible(*id) && self.entries.contains_key(id));
        let mut updates = Vec::new();
        for (&id, bag) in &self.entries {
            if !visible(id) {
                continue;
            }
            let mut known = sent.0.get_mut(&id);
            for (key, entry) in bag {
                let Some((revision, data)) = &entry.replicated else {
                    continue;
                };
                if matches!(id, BagId::Player(_)) && *revision > player_revision_limit {
                    if let Some(keys) = known.as_deref_mut() {
                        keys.remove(key);
                    }
                    continue;
                }
                let previous = known.as_deref().and_then(|bag| bag.get(key));
                let deleted = data == &[0xc0];
                if previous == Some(revision) || (deleted && previous.is_none()) {
                    continue;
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
                updates.push(BagUpdate {
                    id,
                    key: key.clone(),
                    revision: *revision,
                    deleted,
                    payload,
                });
                if updates.len() == MAX_UPDATES {
                    return updates;
                }
            }
        }
        updates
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
