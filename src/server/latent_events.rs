use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque, hash_map::Entry},
    sync::Arc,
    time::{Duration, Instant},
};

use rusty_enet::Packet;

use super::event_limits::{Bucket, Limit};
use crate::{config::StartupState, hash::rage_hash};

use super::script_events::{MAX_EVENT_NAME, MAX_LATENT_EVENT_PAYLOAD};

const MAX_EVENT_BYTES: usize = 2 + MAX_EVENT_NAME + 1 + MAX_LATENT_EVENT_PAYLOAD;
const MAX_OUTGOING: usize = 16;
const MAX_PENDING_BYTES: usize = 2 * MAX_EVENT_BYTES;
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

pub(super) struct LatentPeer {
    received: HashMap<TransferKey, Received>,
    pending_limit: usize,
    pending_count: usize,
    pending_bytes: usize,
    sending: VecDeque<Sending>,
    next_cleanup: Instant,
    legacy_budget: Bucket,
    data_budget: Bucket,
    ack_budget: Bucket,
    ack_flood_budget: Bucket,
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
            next_cleanup: now + CLEANUP_INTERVAL,
            legacy_budget: Bucket::default(),
            data_budget: Bucket::default(),
            ack_budget: Bucket::default(),
            ack_flood_budget: Bucket::default(),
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
            if version == Version::V2
                && !self.acknowledge(header, now)
                && !self.ack_budget.consume(
                    INVALID_ACK.with_convars(
                        state,
                        b"ratelimiter_latenteventackabuse_rate",
                        b"ratelimiter_latenteventackabuse_burst",
                    ),
                    1.0,
                    now,
                )
                && !self.ack_flood_budget.consume(
                    INVALID_ACK_FLOOD.with_convars(
                        state,
                        b"ratelimiter_latenteventackabuseflood_rate",
                        b"ratelimiter_latenteventackabuseflood_burst",
                    ),
                    1.0,
                    now,
                )
            {
                return Receive::Overflow("latent event ACK overflow.");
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

    pub(super) fn enqueue(&mut self, id: u64, bytes: Arc<[u8]>, bps: i32, now: Instant) {
        if self.sending.len() == MAX_OUTGOING
            || self
                .sending
                .iter()
                .map(|event| event.bytes.len())
                .sum::<usize>()
                + bytes.len()
                > MAX_PENDING_BYTES
        {
            return;
        }
        let bps = u32::try_from(bps)
            .ok()
            .filter(|bps| *bps > 0)
            .unwrap_or(DEFAULT_BPS);
        let pieces = vec![SentPiece::Pending; bytes.len().div_ceil(Version::V2.fragment_size())];
        self.sending.push_back(Sending {
            id,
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
    }

    fn acknowledge(&mut self, header: Header, now: Instant) -> bool {
        let Some(event) = self
            .sending
            .iter_mut()
            .find(|event| event.id == header.key.id)
        else {
            return false;
        };
        if event.pieces.len() != header.count
            || !matches!(event.pieces[header.index], SentPiece::Sent)
        {
            return false;
        }
        event.pieces[header.index] = SentPiece::Acked;
        event.remaining -= 1;
        event.last_ack = now;
        true
    }

    pub(super) fn has_transfers(&self) -> bool {
        !self.received.is_empty() || !self.sending.is_empty()
    }

    pub(super) fn tick(
        &mut self,
        now: Instant,
        elapsed: Duration,
        budget: &mut usize,
        mut send: impl FnMut(Packet),
    ) {
        let elapsed = elapsed.min(MAX_SEND_CATCHUP);
        if now >= self.next_cleanup {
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
        self.sending
            .retain(|event| event.remaining != 0 && !event.expired(now));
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
mod tests {
    use super::*;

    fn tick(peer: &mut LatentPeer, now: Instant, send: impl FnMut(Packet)) {
        let mut budget = MAX_SEND_PER_TICK;
        peer.tick(now, Duration::from_millis(20), &mut budget, send);
    }

    fn v2(id: u64, index: usize, count: usize, data: &[u8]) -> Packet {
        Header {
            key: TransferKey {
                version: Version::V2,
                id,
            },
            index,
            count,
        }
        .packet(data)
    }

    #[test]
    fn decodes_a_legacy_message_and_acknowledges_its_nibble_header() {
        let settings = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&settings);
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let packet = [
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00, 0x00, 0x00, 0x00, 0x40, 0x50,
            0x00, 0x26, 0x10, 0x09, 0x00,
        ];
        let Receive::Data { ack, complete } =
            peer.receive(&settings, Version::Legacy, &packet, now)
        else {
            panic!("valid legacy event must be acknowledged");
        };
        assert_eq!(complete, Some((b"a".to_vec(), vec![0x90])));
        assert_eq!(
            &ack.data()[4..],
            &[
                0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0, 0, 0, 0, 0x40, 0
            ]
        );
        assert!(matches!(
            peer.receive(&settings, Version::Legacy, &packet, now),
            Receive::Data { complete: None, .. }
        ));
        assert!(matches!(
            peer.receive(&settings, Version::Legacy, &packet[..18], now),
            Receive::Ignored
        ));
    }

    #[test]
    fn both_versions_share_pending_capacity_until_completion() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&state);
        let now = Instant::now();
        let mut peer = LatentPeer::default();
        peer.set_pending_limit(1);
        let first = v2(4, 1, 2, b"z");
        let legacy = [
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0, 0, 0, 0, 0x40, 0x50, 0, 0x26, 0x10,
            0x09, 0,
        ];
        for _ in 0..2 {
            assert!(matches!(
                peer.receive(&settings, Version::V2, &first.data()[4..], now),
                Receive::Data { complete: None, .. }
            ));
        }
        assert!(matches!(
            peer.receive(&settings, Version::Legacy, &legacy, now),
            Receive::Ignored
        ));
        let mut data = vec![b'x'; 2047];
        data[..3].copy_from_slice(b"\x01\0a");
        let last = v2(4, 0, 2, &data);
        let Receive::Data {
            complete: Some((name, payload)),
            ..
        } = peer.receive(&settings, Version::V2, &last.data()[4..], now)
        else {
            panic!("missing completed transfer")
        };
        assert_eq!(name, b"a");
        assert_eq!(payload.len(), 2045);
        assert_eq!(payload.last(), Some(&b'z'));
        assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
        assert!(matches!(
            peer.receive(&settings, Version::Legacy, &legacy, now),
            Receive::Data {
                complete: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn both_formats_reassemble_the_local_payload_boundary() {
        let settings = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&settings);
        for version in [Version::Legacy, Version::V2] {
            for length in [MAX_LATENT_EVENT_PAYLOAD, MAX_LATENT_EVENT_PAYLOAD + 1] {
                let mut peer = LatentPeer::default();
                let mut bytes = match version {
                    Version::Legacy => b"\0\x02a\0".to_vec(),
                    Version::V2 => b"\x01\0a".to_vec(),
                };
                bytes.resize(bytes.len() + length, 42);
                let size = version.fragment_size();
                let count = bytes.len().div_ceil(size);
                let start = Instant::now();
                let mut delivered = Vec::new();
                for (index, data) in bytes.chunks(size).enumerate() {
                    let packet = match version {
                        Version::Legacy => {
                            let mut body = 1_u64.to_be_bytes().to_vec();
                            let header = ((index as u64) << 31)
                                | ((count as u64) << 14)
                                | ((data.len() as u64) << 4);
                            body.extend_from_slice(&header.to_be_bytes()[2..]);
                            for byte in data {
                                *body.last_mut().unwrap() |= byte >> 4;
                                body.push(byte << 4);
                            }
                            body
                        }
                        Version::V2 => v2(1, index, count, data).data()[4..].to_vec(),
                    };
                    let now = start + Duration::from_millis(index as u64 * 10);
                    let Receive::Data { complete, .. } =
                        peer.receive(&settings, version, &packet, now)
                    else {
                        panic!("fragment {index} rejected")
                    };
                    if let Some((name, payload)) = complete {
                        assert_eq!(name, b"a");
                        assert!(payload.iter().all(|&byte| byte == 42));
                        delivered.push((index, payload.len()));
                    }
                }
                if length == MAX_LATENT_EVENT_PAYLOAD {
                    assert_eq!(delivered, [(count - 1, length)]);
                } else {
                    assert!(delivered.is_empty());
                }
                assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
            }
        }
    }

    #[test]
    fn default_and_unlimited_pending_settings_keep_memory_limits() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&state);
        let now = Instant::now();
        assert_eq!(settings.latent_pending_limit(), 100);
        for limit in [0, settings.latent_pending_limit(), usize::MAX] {
            let mut peer = LatentPeer::default();
            peer.set_pending_limit(limit);
            for id in 0..101 {
                let packet = v2(id, 1, 2, b"x");
                let result = peer.receive(&settings, Version::V2, &packet.data()[4..], now);
                assert_eq!(
                    matches!(result, Receive::Data { .. }),
                    (id as usize) < limit
                );
            }
            assert_eq!(peer.pending_count, limit.min(101));
            tick(&mut peer, now + ENTRY_LIFETIME, |_| unreachable!());
            assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
        }
    }

    #[test]
    fn v2_packet_and_invalid_ack_budgets_are_independent() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut settings = StartupState::write(&state);
        for name in [
            "latentEventFlood",
            "latentEventAckAbuse",
            "latentEventAckAbuseFlood",
        ] {
            settings.set_convar(format!("rateLimiter_{name}_burst").as_bytes(), b"1");
            settings.set_convar(format!("rateLimiter_{name}_rate").as_bytes(), b"1");
        }
        let now = Instant::now();
        let mut peer = LatentPeer::default();
        let data = v2(7, 0, 1, b"\x01\0a\x90");
        let ack = v2(8, 0, 1, &[]);
        let mut receive =
            |packet: &Packet, time| peer.receive(&settings, Version::V2, &packet.data()[4..], time);
        assert!(matches!(receive(&data, now), Receive::Data { .. }));
        for _ in 0..2 {
            assert!(matches!(receive(&ack, now), Receive::Ignored));
        }
        assert!(matches!(
            receive(&ack, now),
            Receive::Overflow("latent event ACK overflow.")
        ));
        assert!(matches!(
            receive(&data, now),
            Receive::Overflow("latent event packet overflow.")
        ));
        assert!(matches!(
            receive(&data, now + Duration::from_secs(1)),
            Receive::Data { complete: None, .. }
        ));
    }

    #[test]
    fn reserves_complete_transfers_and_reclaims_expired_capacity() {
        let settings = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&settings);
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let count = MAX_EVENT_BYTES.div_ceil(Version::V2.fragment_size());
        for id in 0..2 {
            let packet = v2(id, count - 1, count, b"a");
            assert!(matches!(
                peer.receive(&settings, Version::V2, &packet.data()[4..], now),
                Receive::Data { complete: None, .. }
            ));
        }
        let another = v2(2, 0, 1, b"\x01\0a\x90");
        assert!(matches!(
            peer.receive(&settings, Version::V2, &another.data()[4..], now),
            Receive::Ignored
        ));
        let expired = now + ENTRY_LIFETIME;
        tick(&mut peer, expired, |_| {
            panic!("there are no outbound transfers")
        });
        assert_eq!(peer.pending_bytes, 0);
        assert!(matches!(
            peer.receive(&settings, Version::V2, &another.data()[4..], expired),
            Receive::Data {
                complete: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn v2_pacing_caps_bursts_and_waits_after_the_last_fragment() {
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let size = Version::V2.fragment_size();
        let bytes = vec![3; size * 84];
        peer.enqueue(1, bytes.into(), 10_000_000, now);
        let mut sent = Vec::new();
        let mut previous = 0;
        for (elapsed, expected) in [(20, 19), (120, 83), (140, 84), (390, 84), (392, 85)] {
            let mut budget = MAX_SEND_PER_TICK;
            peer.tick(
                now + Duration::from_millis(elapsed),
                Duration::from_millis(elapsed - previous),
                &mut budget,
                |packet| {
                    let (header, data) = Header::read(Version::V2, &packet.data()[4..]).unwrap();
                    assert_eq!(header.index, sent.len() % 84);
                    sent.push(data.len());
                },
            );
            previous = elapsed;
            assert_eq!(sent.len(), expected);
        }
        assert_eq!(sent[..84].iter().sum::<usize>(), size * 84);
    }

    #[test]
    fn v2_transfers_share_the_tick_budget_and_resume_with_the_next_event() {
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        for id in 1..=2 {
            peer.enqueue(id, vec![1; 16_384].into(), 10_000_000, now);
        }
        for (elapsed, expected) in [(20, 1), (40, 2)] {
            let mut budget = 2;
            let mut ids = Vec::new();
            peer.tick(
                now + Duration::from_millis(elapsed),
                Duration::from_millis(20),
                &mut budget,
                |packet| {
                    ids.push(
                        Header::read(Version::V2, &packet.data()[4..])
                            .unwrap()
                            .0
                            .key
                            .id,
                    );
                },
            );
            assert_eq!(budget, 0);
            assert_eq!(ids, [expected; 2]);
        }
    }

    #[test]
    fn sends_at_the_requested_rate_and_retries_only_the_unacknowledged_fragment() {
        let settings = StartupState::new(&crate::config::ServerConfig::default());
        let settings = StartupState::read(&settings);
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let payload = vec![b'x'; 3000];
        peer.enqueue(9, outgoing_payload(b"test", &payload), 2047, now);
        let mut packets = Vec::new();
        tick(&mut peer, now, |packet| packets.push(packet));
        assert_eq!(packets.len(), 1);
        let (header, data) = Header::read(Version::V2, &packets[0].data()[4..]).unwrap();
        assert_eq!((header.key.id, header.index, header.count), (9, 0, 2));
        assert_eq!(&data[..6], b"\x04\0test");

        let unsent_ack = v2(9, 1, 2, &[]);
        peer.receive(&settings, Version::V2, &unsent_ack.data()[4..], now);
        let first_ack = v2(9, 0, 2, &[]);
        peer.receive(&settings, Version::V2, &first_ack.data()[4..], now);
        tick(&mut peer, now + Duration::from_millis(1000), |_| {
            panic!("second fragment was sent too soon")
        });
        tick(&mut peer, now + Duration::from_millis(1001), |packet| {
            packets.push(packet)
        });
        assert_eq!(packets.len(), 2);
        let (header, data) = Header::read(Version::V2, &packets[1].data()[4..]).unwrap();
        assert_eq!((header.index, data.len()), (1, 959));
        tick(&mut peer, now + Duration::from_millis(2002), |packet| {
            packets.push(packet)
        });
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[1].data(), packets[2].data());
        peer.receive(
            &settings,
            Version::V2,
            &unsent_ack.data()[4..],
            now + Duration::from_millis(2002),
        );
        tick(&mut peer, now + Duration::from_secs(3), |_| {
            panic!("transfer is complete")
        });
        assert!(peer.sending.is_empty());
    }
}
