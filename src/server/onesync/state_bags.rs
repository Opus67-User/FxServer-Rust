use std::collections::BTreeMap;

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

    fn name(self) -> String {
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
    pub(in crate::server) payload: Vec<u8>,
}

impl BagUpdate {
    pub(in crate::server) fn mark_sent(self, sent: &mut SentBags) {
        sent.0
            .entry(self.id)
            .or_default()
            .insert(self.key, self.revision);
    }
}

impl Bags {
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
        if key.is_empty()
            || key.len() > MAX_KEY
            || key.contains(&0)
            || data.is_empty()
            || data.len() > MAX_VALUE
        {
            return false;
        }
        let existing = self.entries.get(&id).and_then(|bag| bag.get(key));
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
        }
        entry.local = data.to_vec();
        true
    }

    pub(super) fn remove(&mut self, id: BagId) {
        if let Some(bag) = self.entries.remove(&id) {
            self.keys -= bag.len();
            self.bytes -= bag
                .values()
                .map(|entry| {
                    entry.local.len() + entry.replicated.as_ref().map_or(0, |(_, data)| data.len())
                })
                .sum::<usize>();
        }
    }

    pub(super) fn updates(
        &self,
        sent: &mut SentBags,
        visible: impl Fn(BagId) -> bool,
    ) -> Vec<BagUpdate> {
        sent.0
            .retain(|id, _| visible(*id) && self.entries.contains_key(id));
        let mut updates = Vec::new();
        for (&id, bag) in &self.entries {
            if !visible(id) {
                continue;
            }
            let known = sent.0.get(&id);
            for (key, entry) in bag {
                let Some((revision, data)) = &entry.replicated else {
                    continue;
                };
                if known.and_then(|bag| bag.get(key)) == Some(revision) {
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
