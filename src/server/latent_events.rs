mod ack_log;

use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque, hash_map::Entry},
    sync::Arc,
    time::{Duration, Instant},
};

use rusty_enet::Packet;

use self::ack_log::{AckLog, Limited, Reason};
use super::event_limits::{Bucket, Limit};
use crate::{config::StartupState, hash::rage_hash};

use super::script_events::{MAX_EVENT_NAME, MAX_LATENT_EVENT_PAYLOAD, MAX_SENT_EVENT_PAYLOAD};

const MAX_EVENT_BYTES: usize = 2 + MAX_EVENT_NAME + 1 + MAX_LATENT_EVENT_PAYLOAD;
const MAX_PENDING_BYTES: usize = 2 * MAX_EVENT_BYTES;
const MAX_SENDING_BYTES: usize = 2 * (2 + MAX_EVENT_NAME + MAX_SENT_EVENT_PAYLOAD);
const MAX_SENDING: usize = 65_536;
const MAX_COMPLETED: usize = 8192;
const DEFAULT_BPS: u32 = 25_000;
const RETRY_DELAY: Duration = Duration::from_millis(250);
const ENTRY_LIFETIME: Duration = Duration::from_secs(120);
const CLEANUP_INTERVAL: Duration = Duration::from_secs(1);
const MAX_SEND_PER_TRANSFER: usize = 64;
pub(super) const MAX_SEND_PER_TICK: usize = 1024;
const MAX_SEND_CATCHUP: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Version {
    Legacy,
    V2,
}

impl Version {
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::Legacy => "msgReassembledEvent",
            Self::V2 => "msgReassembledEventV2",
        }
    }

    fn fragment_size(self) -> usize {
        match self {
            Self::Legacy => 1023,
            Self::V2 => 2047,
        }
    }

    fn event(self, bytes: &[u8]) -> Option<(&[u8], &[u8])> {
        let (size, tail) = bytes.split_first_chunk::<2>()?;
        let size = match self {
            Self::Legacy => u16::from_be_bytes(*size),
            Self::V2 => u16::from_le_bytes(*size),
        };
        let (name, payload) = tail.split_at_checked(usize::from(size))?;
        let name = match self {
            Self::Legacy => name.strip_suffix(&[0])?,
            Self::V2 => name.strip_suffix(&[0]).unwrap_or(name),
        };
        (!name.is_empty()
            && name.len() <= MAX_EVENT_NAME
            && payload.len() <= MAX_LATENT_EVENT_PAYLOAD
            && !name.contains(&0))
        .then_some((name, payload))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TransferKey {
    version: Version,
    id: u64,
}

#[derive(Clone, Copy)]
struct Header {
    key: TransferKey,
    index: usize,
    count: usize,
}

impl Header {
    fn read(version: Version, body: &[u8]) -> Option<(Self, Cow<'_, [u8]>)> {
        let (id, index, count, data) = match version {
            Version::Legacy => {
                let (header, _) = body.split_first_chunk::<14>()?;
                let low = u32::from_be_bytes(header[..4].try_into().ok()?);
                let high = u32::from_be_bytes(header[4..8].try_into().ok()?);
                let mut packed = [0; 8];
                packed[2..].copy_from_slice(&header[8..]);
                let packed = u64::from_be_bytes(packed);
                let index = (packed >> 31) as usize;
                let count = ((packed >> 14) & 0x1ffff) as usize;
                let length = ((packed >> 4) & 0x3ff) as usize;
                if body.len() != 14 + length {
                    return None;
                }
                let bytes = body[13..]
                    .windows(2)
                    .map(|pair| (pair[0] << 4) | (pair[1] >> 4))
                    .collect();
                (
                    (u64::from(high) << 32) | u64::from(low),
                    index,
                    count,
                    Cow::Owned(bytes),
                )
            }
            Version::V2 => {
                let (id, rest) = body.split_first_chunk::<8>()?;
                let (index, rest) = rest.split_first_chunk::<2>()?;
                let (count, data) = rest.split_first_chunk::<2>()?;
                (
                    u64::from_le_bytes(*id),
                    usize::from(u16::from_le_bytes(*index)),
                    usize::from(u16::from_le_bytes(*count)),
                    Cow::Borrowed(data),
                )
            }
        };
        let fragment_size = version.fragment_size();
        if index >= count || count > MAX_EVENT_BYTES.div_ceil(fragment_size) {
            return None;
        }
        if !data.is_empty()
            && (data.len() > fragment_size
                || (index + 1 < count && data.len() != fragment_size)
                || index * fragment_size + data.len() > MAX_EVENT_BYTES)
        {
            return None;
        }
        Some((
            Self {
                key: TransferKey { version, id },
                index,
                count,
            },
            data,
        ))
    }

    fn packet(self, data: &[u8]) -> Packet {
        let mut bytes = Vec::with_capacity(18 + data.len());
        bytes.extend_from_slice(&rage_hash(self.key.version.message().bytes()).to_le_bytes());
        match self.key.version {
            Version::Legacy => {
                debug_assert!(data.is_empty());
                bytes.extend_from_slice(&(self.key.id as u32).to_be_bytes());
                bytes.extend_from_slice(&((self.key.id >> 32) as u32).to_be_bytes());
                let packed = (self.index as u64) << 31 | (self.count as u64) << 14;
                bytes.extend_from_slice(&packed.to_be_bytes()[2..]);
                Packet::unreliable(bytes)
            }
            Version::V2 => {
                bytes.extend_from_slice(&self.key.id.to_le_bytes());
                bytes.extend_from_slice(&(self.index as u16).to_le_bytes());
                bytes.extend_from_slice(&(self.count as u16).to_le_bytes());
                bytes.extend_from_slice(data);
                Packet::always_unreliable(bytes)
            }
        }
    }
}

pub(super) fn outgoing_payload(name: &[u8], payload: &[u8]) -> Arc<[u8]> {
    let mut bytes = Vec::with_capacity(2 + name.len() + payload.len());
    bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(payload);
    bytes.into()
}

struct Receiving {
    pieces: Vec<Option<Vec<u8>>>,
    remaining: usize,
    bytes: usize,
    reserved: usize,
    updated: Instant,
}

enum Received {
    Pending(Receiving),
    Complete { count: usize, updated: Instant },
}

pub(super) enum Receive {
    Ignored,
    Overflow(&'static str),
    Data {
        ack: Packet,
        complete: Option<(Vec<u8>, Vec<u8>)>,
    },
}

const FRAGMENT_FLOOD: Limit = Limit {
    rate: 150.0,
    burst: 175.0,
};
const INVALID_ACK: Limit = Limit {
    rate: 100.0,
    burst: 200.0,
};
const INVALID_ACK_FLOOD: Limit = Limit {
    rate: 500.0,
    burst: 1000.0,
};

pub(super) struct FirstDrop;

pub(super) struct LatentPeer {
    received: HashMap<TransferKey, Received>,
    pending_limit: usize,
    pending_count: usize,
    pending_bytes: usize,
    sending: VecDeque<Sending>,
    sending_bytes: usize,
    dropping: bool,
    next_cleanup: Instant,
    legacy_budget: Bucket,
    data_budget: Bucket,
    ack_budget: Bucket,
    ack_flood_budget: Bucket,
    ack_log: Option<Box<AckLog>>,
    ack_report: Option<serde_json::Value>,
}

impl Default for LatentPeer {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            received: HashMap::new(),
            pending_limit: crate::config::DEFAULT_LATENT_PENDING,
            pending_count: 0,
            pending_bytes: 0,
            sending: VecDeque::new(),
            sending_bytes: 0,
            dropping: false,
            next_cleanup: now + CLEANUP_INTERVAL,
            legacy_budget: Bucket::default(),
            data_budget: Bucket::default(),
            ack_budget: Bucket::default(),
            ack_flood_budget: Bucket::default(),
            ack_log: None,
            ack_report: None,
        }
    }
}

impl LatentPeer {
    pub(super) fn set_pending_limit(&mut self, limit: usize) {
        self.pending_limit = limit;
    }

    pub(super) fn receive(
        &mut self,
        state: &StartupState,
        version: Version,
        body: &[u8],
        now: Instant,
    ) -> Receive {
        let Some((header, data)) = Header::read(version, body) else {
            return Receive::Ignored;
        };
        if data.is_empty() {
            if version == Version::V2 {
                let reason = self.acknowledge(header, now);
                let limited = self.limit_acknowledgement(state, reason, now);
                self.log_acknowledgement(state, header, reason, limited, now);
                if limited == Limited::Overflow {
                    return Receive::Overflow("latent event ACK overflow.");
                }
            }
            return Receive::Ignored;
        }
        let allowed = match version {
            Version::Legacy => self.legacy_budget.consume(FRAGMENT_FLOOD, 1.0, now),
            Version::V2 => self.data_budget.consume(
                FRAGMENT_FLOOD.with_convars(
                    state,
                    b"ratelimiter_latenteventflood_rate",
                    b"ratelimiter_latenteventflood_burst",
                ),
                1.0,
                now,
            ),
        };
        if !allowed {
            return Receive::Overflow("latent event packet overflow.");
        }

        let has_capacity =
            self.pending_count < self.pending_limit && self.received.len() < MAX_COMPLETED;
        let reservation = (header.count * version.fragment_size()).min(MAX_EVENT_BYTES);
        let mut event = match self.received.entry(header.key) {
            Entry::Occupied(entry) => entry,
            Entry::Vacant(entry)
                if has_capacity && self.pending_bytes + reservation <= MAX_PENDING_BYTES =>
            {
                self.pending_count += 1;
                self.pending_bytes += reservation;
                entry.insert_entry(Received::Pending(Receiving {
                    pieces: vec![None; header.count],
                    remaining: header.count,
                    bytes: 0,
                    reserved: reservation,
                    updated: now,
                }))
            }
            Entry::Vacant(_) => return Receive::Ignored,
        };
        match event.get_mut() {
            Received::Complete { count, updated } => {
                if *count != header.count {
                    return Receive::Ignored;
                }
                *updated = now;
            }
            Received::Pending(receiving) => {
                if receiving.pieces.len() != header.count {
                    return Receive::Ignored;
                }
                let piece = &mut receiving.pieces[header.index];
                if piece.is_none() {
                    receiving.bytes += data.len();
                    receiving.remaining -= 1;
                    receiving.updated = now;
                    *piece = Some(data.into_owned());
                }
                if receiving.remaining == 0 {
                    self.pending_count -= 1;
                    self.pending_bytes -= receiving.reserved;
                    let mut bytes = Vec::with_capacity(receiving.bytes);
                    for piece in receiving.pieces.iter().flatten() {
                        bytes.extend_from_slice(piece);
                    }
                    event.insert(Received::Complete {
                        count: header.count,
                        updated: now,
                    });
                    return Receive::Data {
                        ack: header.packet(&[]),
                        complete: version
                            .event(&bytes)
                            .map(|(name, payload)| (name.to_vec(), payload.to_vec())),
                    };
                }
            }
        }
        Receive::Data {
            ack: header.packet(&[]),
            complete: None,
        }
    }

    fn limit_acknowledgement(
        &mut self,
        state: &StartupState,
        reason: Reason,
        now: Instant,
    ) -> Limited {
        let allowed = reason == Reason::Accepted
            || self.ack_budget.consume(
                INVALID_ACK.with_convars(
                    state,
                    b"ratelimiter_latenteventackabuse_rate",
                    b"ratelimiter_latenteventackabuse_burst",
                ),
                1.0,
                now,
            );
        if allowed {
            return Limited::No;
        }
        let flood = INVALID_ACK_FLOOD.with_convars(
            state,
            b"ratelimiter_latenteventackabuseflood_rate",
            b"ratelimiter_latenteventackabuseflood_burst",
        );
        if self.ack_flood_budget.consume(flood, 1.0, now) {
            Limited::Soft
        } else {
            Limited::Overflow
        }
    }

    fn log_acknowledgement(
        &mut self,
        state: &StartupState,
        header: Header,
        reason: Reason,
        limited: Limited,
        now: Instant,
    ) {
        if !state.logs_latent_acknowledgements() {
            self.ack_log = None;
            return;
        }
        let log = self
            .ack_log
            .get_or_insert_with(|| Box::new(AckLog::new(now)));
        self.ack_report = log.observe(header, reason, limited, &self.sending, now);
    }

    pub(super) fn take_acknowledgement_report(&mut self) -> Option<serde_json::Value> {
        self.ack_report.take()
    }

    pub(super) fn enqueue(
        &mut self,
        id: u64,
        bytes: Arc<[u8]>,
        bps: i32,
        now: Instant,
    ) -> Result<(), FirstDrop> {
        if self.sending.len() >= MAX_SENDING || bytes.len() > MAX_SENDING_BYTES - self.sending_bytes
        {
            let first = !std::mem::replace(&mut self.dropping, true);
            return if first { Err(FirstDrop) } else { Ok(()) };
        }
        self.dropping = false;
        let bps = u32::try_from(bps)
            .ok()
            .filter(|bps| *bps > 0)
            .unwrap_or(DEFAULT_BPS);
        let pieces = vec![SentPiece::Pending; bytes.len().div_ceil(Version::V2.fragment_size())];
        self.sending_bytes += bytes.len();
        self.sending.push_back(Sending {
            id,
            bps,
            sends: 0,
            retries: 0,
            interval: Duration::from_millis(
                (1000 * Version::V2.fragment_size() as u64 / u64::from(bps)).max(1),
            ),
            remaining: pieces.len(),
            pieces,
            bytes,
            next_index: 0,
            last_send: None,
            retry_after: None,
            last_ack: now,
        });
        Ok(())
    }

    fn acknowledge(&mut self, header: Header, now: Instant) -> Reason {
        let Some(event) = self
            .sending
            .iter_mut()
            .rev()
            .find(|event| event.id == header.key.id)
        else {
            return Reason::UnknownEvent;
        };
        if event.pieces.len() != header.count {
            return Reason::FragmentCountMismatch;
        }
        match event.pieces[header.index] {
            SentPiece::Pending => return Reason::UnsentFragment,
            SentPiece::Acked => return Reason::Duplicate,
            SentPiece::Sent => {}
        }
        event.pieces[header.index] = SentPiece::Acked;
        event.remaining -= 1;
        event.last_ack = now;
        Reason::Accepted
    }

    pub(super) fn prepare_tick(&mut self, now: Instant, enabled: bool) -> bool {
        if !self.received.is_empty() && now >= self.next_cleanup {
            self.next_cleanup = now + CLEANUP_INTERVAL;
            self.received.retain(|_, entry| match entry {
                Received::Complete { updated, .. } => now.duration_since(*updated) < ENTRY_LIFETIME,
                Received::Pending(event) => {
                    if now.duration_since(event.updated) < ENTRY_LIFETIME {
                        true
                    } else {
                        self.pending_count -= 1;
                        self.pending_bytes -= event.reserved;
                        false
                    }
                }
            });
        }
        self.sending.retain(|event| {
            let keep = event.remaining != 0 && !event.expired(now);
            if !keep {
                self.sending_bytes -= event.bytes.len();
                if let Some(log) = &mut self.ack_log {
                    log.retire(event, now);
                }
            }
            keep
        });
        enabled && !self.sending.is_empty()
    }

    pub(super) fn send_due(
        &mut self,
        now: Instant,
        elapsed: Duration,
        budget: &mut usize,
        mut send: impl FnMut(Packet),
    ) {
        let elapsed = elapsed.min(MAX_SEND_CATCHUP);
        for _ in 0..self.sending.len() {
            if *budget == 0 {
                break;
            }
            let mut event = self.sending.pop_front().unwrap();
            event.send_due(now, elapsed, budget, &mut send);
            self.sending.push_back(event);
        }
    }
}

#[derive(Clone, Copy)]
enum SentPiece {
    Pending,
    Sent,
    Acked,
}

struct Sending {
    id: u64,
    bps: u32,
    sends: u64,
    retries: u64,
    bytes: Arc<[u8]>,
    interval: Duration,
    pieces: Vec<SentPiece>,
    remaining: usize,
    next_index: usize,
    last_send: Option<Instant>,
    retry_after: Option<Instant>,
    last_ack: Instant,
}

impl Sending {
    fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.last_ack) >= ENTRY_LIFETIME.max(4 * self.interval)
    }

    fn send_due(
        &mut self,
        now: Instant,
        elapsed: Duration,
        budget: &mut usize,
        send: &mut impl FnMut(Packet),
    ) {
        if self.retry_after.is_some_and(|until| now <= until) {
            self.last_send = Some(now);
            return;
        }
        if self.last_send.is_some_and(|last| {
            now.saturating_duration_since(last).as_millis() <= self.interval.as_millis()
        }) {
            return;
        }
        self.last_send = Some(now);
        let due =
            (elapsed.as_millis().saturating_sub(1) / self.interval.as_millis()).max(1) as usize;
        let version = Version::V2;
        for _ in 0..due.min(MAX_SEND_PER_TRANSFER).min(*budget) {
            let Some(index) = (self.next_index..self.pieces.len())
                .find(|&index| !matches!(self.pieces[index], SentPiece::Acked))
            else {
                self.next_index = 0;
                self.retry_after = Some(now + RETRY_DELAY);
                break;
            };
            let offset = index * version.fragment_size();
            let data =
                &self.bytes[offset..(offset + version.fragment_size()).min(self.bytes.len())];
            let header = Header {
                key: TransferKey {
                    version,
                    id: self.id,
                },
                index,
                count: self.pieces.len(),
            };
            self.sends += 1;
            self.retries += u64::from(matches!(self.pieces[index], SentPiece::Sent));
            self.pieces[index] = SentPiece::Sent;
            self.next_index = index + 1;
            *budget -= 1;
            send(header.packet(data));
            if self.next_index == self.pieces.len() {
                self.next_index = 0;
                self.retry_after = Some(now + RETRY_DELAY);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod assembly_tests;
