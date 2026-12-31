use std::collections::{BTreeMap, HashMap};

use crate::{config::StartupState, server::event_limits::Limit};

const MAX_DATA: usize = 128;
const UPDATES: Limit = Limit {
    rate: 75.0,
    burst: 125.0,
};

#[derive(Default)]
pub(super) struct Arrays {
    buckets: HashMap<i32, BTreeMap<(u8, u16), Element>>,
    budgets: HashMap<u16, Budget>,
    slots: HashMap<u16, Slot>,
    revision: u64,
    limit: Option<Limit>,
    redm: bool,
}

struct Element {
    owner: u16,
    data: Vec<u8>,
    revision: u64,
}

#[derive(Default)]
struct Slot {
    departed_at: u64,
    delivered: BTreeMap<(u8, u16), u64>,
}

struct Budget {
    credit: f64,
    updated_at: u64,
}

impl Arrays {
    pub(super) fn new(redm: bool) -> Self {
        Self {
            redm,
            ..Self::default()
        }
    }

    fn capacity(&self, handler: u8) -> u16 {
        match (self.redm, handler) {
            (false, 4 | 7) => 50,
            (true, 16) => 400,
            _ => 0,
        }
    }

    pub(super) fn read_limit(&mut self, state: &crate::config::SharedStartupState) {
        self.limit.get_or_insert_with(|| {
            UPDATES.with_convars(
                &StartupState::read(state),
                b"ratelimiter_arrayupdate_rate",
                b"ratelimiter_arrayupdate_burst",
            )
        });
    }

    pub(super) fn receive(&mut self, player: u16, slot: u16, bucket: i32, now: u64, body: &[u8]) {
        let limit = self.limit.unwrap_or(UPDATES);
        let budget = self.budgets.entry(player).or_insert(Budget {
            credit: limit.burst,
            updated_at: now,
        });
        let elapsed = now.saturating_sub(budget.updated_at) as f64 / 1000.0;
        budget.credit = (budget.credit + elapsed * limit.rate).min(limit.burst);
        budget.updated_at = now;
        if budget.credit < 1.0 {
            return;
        }
        budget.credit -= 1.0;

        let Some((&[handler, low_index, high_index, low_size, high_size], data)) =
            body.split_first_chunk::<5>()
        else {
            return;
        };
        let index = u16::from_le_bytes([low_index, high_index]);
        let size = usize::from(u16::from_le_bytes([low_size, high_size]));
        if index >= self.capacity(handler) || size != data.len() || size > MAX_DATA {
            return;
        }

        let key = (handler, index);
        if data.is_empty() {
            if let Some(elements) = self.buckets.get_mut(&bucket)
                && elements
                    .get(&key)
                    .is_some_and(|element| element.owner == player)
            {
                elements.remove(&key);
            }
            return;
        }

        let elements = self.buckets.entry(bucket).or_default();
        if elements
            .get(&key)
            .is_some_and(|element| element.owner != player)
        {
            return;
        }
        self.revision += 1;
        self.slots
            .entry(slot)
            .or_default()
            .delivered
            .insert(key, self.revision);
        elements.insert(
            key,
            Element {
                owner: player,
                data: data.to_vec(),
                revision: self.revision,
            },
        );
    }

    pub(super) fn send(&mut self, slot: u16, bucket: i32, mut send: impl FnMut(&[u8]) -> bool) {
        let Some(elements) = self.buckets.get(&bucket) else {
            return;
        };
        let slot = self.slots.entry(slot).or_default();
        for (&key, element) in elements {
            if element.revision <= slot.departed_at
                || slot.delivered.get(&key) == Some(&element.revision)
            {
                continue;
            }
            let (handler, index) = key;
            let mut payload = Vec::with_capacity(11 + element.data.len());
            payload.push(handler);
            payload.extend_from_slice(&element.owner.to_le_bytes());
            payload.extend_from_slice(&u32::from(index).to_le_bytes());
            payload.extend_from_slice(&(element.data.len() as u32).to_le_bytes());
            payload.extend_from_slice(&element.data);
            if send(&payload) {
                slot.delivered.insert(key, element.revision);
            }
        }
    }

    pub(super) fn remove_player(&mut self, player: u16, slot: u16) {
        self.budgets.remove(&player);
        if self.buckets.is_empty() {
            return;
        }
        self.slots.insert(
            slot,
            Slot {
                departed_at: self.revision,
                ..Slot::default()
            },
        );
        for elements in self.buckets.values_mut() {
            elements.retain(|_, element| element.owner != player);
        }
    }

    pub(super) fn prune(&mut self, active_buckets: impl Fn(i32) -> bool) {
        self.buckets
            .retain(|bucket, elements| !elements.is_empty() && active_buckets(*bucket));
        if self.buckets.is_empty() {
            self.slots.clear();
        }
    }

    pub(super) fn has_elements(&self) -> bool {
        !self.buckets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returning_slot_receives_original_bucket_value() {
        let mut arrays = Arrays::default();
        arrays.receive(10, 1, 7, 0, &[4, 49, 0, 1, 0, b'A']);
        arrays.receive(20, 2, 8, 0, &[4, 49, 0, 1, 0, b'B']);

        for (bucket, owner, value) in [(7, 10, b'A'), (8, 20, b'B'), (7, 10, b'A')] {
            let mut packets = Vec::new();
            arrays.send(3, bucket, |packet| {
                packets.push(packet.to_vec());
                true
            });
            assert_eq!(
                packets,
                [[4, owner, 0, 49, 0, 0, 0, 1, 0, 0, 0, value]],
                "delivery in bucket {bucket}"
            );
            arrays.send(3, bucket, |_| {
                panic!("duplicate delivery in bucket {bucket}")
            });
        }
    }

    #[test]
    fn only_a_successful_delivery_replaces_the_observers_value() {
        let mut arrays = Arrays::default();
        arrays.receive(10, 1, 7, 0, &[4, 49, 0, 1, 0, b'A']);
        arrays.receive(20, 2, 8, 0, &[4, 49, 0, 1, 0, b'B']);
        arrays.receive(10, 1, 7, 0, &[7, 49, 0, 1, 0, b'C']);

        arrays.send(1, 7, |_| panic!("owner echo"));
        let mut attempts = Vec::new();
        for (bucket, success) in [(8, false), (7, true), (8, true), (7, true)] {
            arrays.send(1, bucket, |packet| {
                attempts.push((bucket, packet[0], packet[11]));
                success
            });
        }
        assert_eq!(attempts, [(8, 4, b'B'), (8, 4, b'B'), (7, 4, b'A')]);
    }

    #[test]
    fn reused_slot_only_receives_writes_after_departure() {
        let mut arrays = Arrays::default();
        arrays.receive(10, 4, 0, 0, &[4, 1, 0, 1, 0, 3]);
        arrays.receive(12, 6, 9, 0, &[4, 1, 0, 1, 0, 5]);
        arrays.send(5, 0, |_| true);
        arrays.remove_player(11, 5);
        for bucket in [0, 9, 0] {
            arrays.send(5, bucket, |_| {
                panic!("old update replayed to recycled slot")
            });
        }
        arrays.receive(10, 4, 0, 1, &[4, 1, 0, 1, 0, 8]);
        let mut received = Vec::new();
        for bucket in [0, 9, 0] {
            arrays.send(5, bucket, |packet| {
                received.push(packet[11]);
                true
            });
        }
        assert_eq!(received, [8]);
    }

    #[test]
    fn enforces_array_ownership_and_independent_ingress_bursts() {
        let mut arrays = Arrays::default();
        let first = [7, 0, 0, 1, 0, 10];
        let second = [7, 0, 0, 1, 0, 20];
        let clear = [7, 0, 0, 0, 0];
        arrays.receive(1, 1, 0, 0, &first);
        arrays.receive(2, 2, 0, 0, &second);
        arrays.receive(2, 2, 0, 0, &clear);
        arrays.send(2, 0, |payload| {
            assert_eq!(payload[11], 10);
            false
        });
        let mut sent = 0;
        arrays.send(2, 0, |payload| {
            assert_eq!(payload[11], 10);
            sent += 1;
            true
        });
        arrays.send(2, 0, |_| panic!("already sent to peer"));
        assert_eq!(sent, 1);
        arrays.receive(1, 1, 0, 0, &clear);
        arrays.send(3, 0, |_| panic!("cleared entry has no stock owner to send"));
        for _ in 2..125 {
            arrays.receive(1, 1, 0, 0, &[]);
        }
        arrays.receive(1, 1, 0, 0, &first);
        arrays.send(3, 0, |_| panic!("first player exhausted their burst"));
        arrays.receive(2, 2, 0, 0, &second);
        arrays.send(3, 0, |payload| {
            assert_eq!(payload[11], 20);
            true
        });
        arrays.receive(2, 2, 0, 0, &clear);
        arrays.receive(1, 1, 0, 14, &first);
        arrays.send(3, 0, |payload| {
            assert_eq!(payload[11], 10);
            true
        });
        arrays.prune(|_| false);
        assert!(!arrays.has_elements());
    }
}
