use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

use super::{ENTRY_LIFETIME, Header, Sending};

const WINDOW: Duration = Duration::from_secs(5);
const PLAYER_INTERVAL: Duration = Duration::from_secs(10);
const LINES_PER_SECOND: u32 = 4;
const MAX_RETIRED: usize = 256;
const MAX_SHOWN_NAME: usize = 64;
const KINDS: [&str; 2] = ["soft_limit", "overflow"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reason {
    Accepted,
    Duplicate,
    InvalidEnvelope,
    UnknownEvent,
    UnknownTarget,
    FragmentCountMismatch,
    UnsentFragment,
    RetiredCompleted,
    RetiredExpired,
    RetiredDisconnected,
}

impl Reason {
    const ALL: [(Self, &str); 10] = [
        (Self::Accepted, "accepted"),
        (Self::Duplicate, "duplicate"),
        (Self::InvalidEnvelope, "invalid_envelope"),
        (Self::UnknownEvent, "unknown_event"),
        (Self::UnknownTarget, "unknown_target"),
        (Self::FragmentCountMismatch, "fragment_count_mismatch"),
        (Self::UnsentFragment, "unsent_fragment"),
        (Self::RetiredCompleted, "retired_completed"),
        (Self::RetiredExpired, "retired_expired"),
        (Self::RetiredDisconnected, "retired_disconnected"),
    ];

    fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

struct Retired {
    id: u64,
    fragments: usize,
    reason: Reason,
    at: Instant,
    transfer: Map<String, Value>,
}

pub(super) struct AckLog {
    counts: BTreeMap<Reason, u64>,
    started: Option<Instant>,
    last_ack: Instant,
    longest_gap: Duration,
    soft_limits: u64,
    overflows: u64,
    logged: [Option<Instant>; 2],
    retired: VecDeque<Retired>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Limited {
    No,
    Soft,
    Overflow,
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

fn describe(event: &Sending, now: Instant) -> Map<String, Value> {
    let (size, text) = event.bytes.split_at(event.bytes.len().min(2));
    let length = size.try_into().map_or(0, u16::from_le_bytes);
    let name: String = text
        .iter()
        .take(usize::from(length).min(MAX_SHOWN_NAME))
        .map(|&byte| match byte {
            b' '..=b'~' => char::from(byte),
            _ => '?',
        })
        .collect();
    let age = |at: Option<Instant>| at.map_or(0, |at| millis(now.duration_since(at)));
    let transfer = json!({
        "event_name": name,
        "payload_bytes": event.bytes.len(),
        "bps": event.bps,
        "pending_targets": u8::from(event.remaining != 0),
        "expected_fragments": event.pieces.len(),
        "acked_fragments": event.pieces.len() - event.remaining,
        "observed_sends": event.sends,
        "observed_retries": event.retries,
        "last_send_age_ms": age(event.last_send),
        "no_progress_age_ms": age(Some(event.last_ack)),
        "retired_age_ms": 0,
    });
    match transfer {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

impl AckLog {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            counts: BTreeMap::new(),
            started: None,
            last_ack: now,
            longest_gap: Duration::ZERO,
            soft_limits: 0,
            overflows: 0,
            logged: [None; 2],
            retired: VecDeque::new(),
        }
    }

    pub(super) fn retire(&mut self, event: &Sending, now: Instant) {
        if self.retired.len() == MAX_RETIRED {
            self.retired.pop_front();
        }
        self.retired.push_back(Retired {
            id: event.id,
            fragments: event.pieces.len(),
            reason: if event.remaining == 0 {
                Reason::RetiredCompleted
            } else {
                Reason::RetiredExpired
            },
            at: now,
            transfer: describe(event, now),
        });
    }

    pub(super) fn observe(
        &mut self,
        header: Header,
        reason: Reason,
        limited: Limited,
        sending: &VecDeque<Sending>,
        now: Instant,
    ) -> Option<Value> {
        let active = sending.iter().find(|event| event.id == header.key.id);
        let retired = self.retired.iter().rev().find(|entry| {
            entry.id == header.key.id
                && entry.fragments == header.count
                && now.duration_since(entry.at) < ENTRY_LIFETIME
        });
        let (reason, transfer) = match (active, retired) {
            (Some(event), _) => (reason, Some(describe(event, now))),
            (None, Some(entry)) => {
                let mut transfer = entry.transfer.clone();
                let age = millis(now.duration_since(entry.at));
                transfer.insert("retired_age_ms".into(), age.into());
                (entry.reason, Some(transfer))
            }
            (None, None) => (reason, None),
        };
        if self
            .started
            .is_none_or(|started| now.duration_since(started) >= WINDOW)
        {
            self.counts.clear();
            self.soft_limits = 0;
            self.overflows = 0;
            self.longest_gap = Duration::ZERO;
        }
        let gap = self
            .started
            .map_or(Duration::ZERO, |_| now.duration_since(self.last_ack));
        if self.counts.is_empty() {
            self.started = Some(now);
        }
        let started = self.started.unwrap_or(now);
        self.longest_gap = self.longest_gap.max(gap);
        self.last_ack = now;
        *self.counts.entry(reason).or_default() += 1;
        self.soft_limits += u64::from(limited != Limited::No);
        self.overflows += u64::from(limited == Limited::Overflow);
        let kind = match limited {
            Limited::No => return None,
            Limited::Soft => 0,
            Limited::Overflow => 1,
        };
        if self.logged[kind].is_some_and(|last| now.duration_since(last) < PLAYER_INTERVAL) {
            return None;
        }
        self.logged[kind] = Some(now);
        if !line_allowed(kind, now) {
            return None;
        }
        let counts: Map<_, _> = Reason::ALL
            .into_iter()
            .map(|(reason, name)| {
                let count = self.counts.get(&reason).copied().unwrap_or_default();
                (name.to_owned(), count.into())
            })
            .collect();
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut record = json!({
            "schema": 1,
            "kind": KINDS[kind],
            "timestamp_ms": millis(timestamp),
            "event_id": header.key.id.to_string(),
            "packet_index": header.index,
            "packet_count": header.count,
            "reason": reason.name(),
            "window_ms": millis(now.duration_since(started)),
            "last_ack_gap_ms": millis(gap),
            "max_ack_gap_ms": millis(self.longest_gap),
            "counts": counts,
            "soft_limits": self.soft_limits,
            "overflows": self.overflows,
            "active_outbound_events": sending.len(),
        });
        if let Some(transfer) = transfer {
            record["transfer"] = transfer.into();
        }
        Some(record)
    }
}

fn line_allowed(kind: usize, now: Instant) -> bool {
    static LINES: Mutex<[Option<(Instant, u32)>; 2]> = Mutex::new([None; 2]);
    let mut lines = LINES.lock().unwrap_or_else(PoisonError::into_inner);
    let (started, count) = lines[kind]
        .filter(|(started, _)| now.saturating_duration_since(*started) < Duration::from_secs(1))
        .unwrap_or((now, 0));
    lines[kind] = Some((started, count + 1));
    count < LINES_PER_SECOND
}
