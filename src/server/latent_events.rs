use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque, hash_map::Entry},
    sync::Arc,
    time::{Duration, Instant},
};

use rusty_enet::Packet;

use crate::hash::rage_hash;

use super::script_events::{MAX_EVENT_NAME, MAX_LATENT_EVENT_PAYLOAD};

const MAX_EVENT_BYTES: usize = 2 + MAX_EVENT_NAME + 1 + MAX_LATENT_EVENT_PAYLOAD;
const MAX_PENDING: usize = 16;
const MAX_PENDING_BYTES: usize = 2 * MAX_EVENT_BYTES;
const MAX_COMPLETED: usize = 8192;
const DEFAULT_BPS: u32 = 25_000;
const RETRY_DELAY: Duration = Duration::from_millis(250);
const ENTRY_LIFETIME: Duration = Duration::from_secs(120);
const CLEANUP_INTERVAL: Duration = Duration::from_secs(1);
const MAX_SEND_PER_PEER_TICK: usize = 16;
const MAX_SEND_CATCHUP: Duration = Duration::from_millis(20);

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

struct PacketBudget {
    tokens: f64,
    updated: Instant,
}

impl PacketBudget {
    fn consume(&mut self, now: Instant, rate: f64, burst: f64) -> bool {
        self.tokens =
            (self.tokens + now.duration_since(self.updated).as_secs_f64() * rate).min(burst);
        self.updated = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

pub(super) struct LatentPeer {
    received: HashMap<TransferKey, Received>,
    pending_count: usize,
    pending_bytes: usize,
    sending: VecDeque<Sending>,
    next_cleanup: Instant,
    data_budget: PacketBudget,
    ack_budget: PacketBudget,
    ack_flood_budget: PacketBudget,
}

impl Default for LatentPeer {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            received: HashMap::new(),
            pending_count: 0,
            pending_bytes: 0,
            sending: VecDeque::new(),
            next_cleanup: now + CLEANUP_INTERVAL,
            data_budget: PacketBudget {
                tokens: 175.0,
                updated: now,
            },
            ack_budget: PacketBudget {
                tokens: 200.0,
                updated: now,
            },
            ack_flood_budget: PacketBudget {
                tokens: 1000.0,
                updated: now,
            },
        }
    }
}

impl LatentPeer {
    pub(super) fn receive(&mut self, version: Version, body: &[u8], now: Instant) -> Receive {
        let Some((header, data)) = Header::read(version, body) else {
            return Receive::Ignored;
        };
        if data.is_empty() {
            if version == Version::V2
                && !self.acknowledge(header, now)
                && !self.ack_budget.consume(now, 100.0, 200.0)
                && !self.ack_flood_budget.consume(now, 500.0, 1000.0)
            {
                return Receive::Overflow("latent event ACK overflow.");
            }
            return Receive::Ignored;
        }
        if !self.data_budget.consume(now, 150.0, 175.0) {
            return Receive::Overflow("latent event packet overflow.");
        }

        let has_capacity = self.pending_count < MAX_PENDING && self.received.len() < MAX_COMPLETED;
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
        if self.sending.len() == MAX_PENDING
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
            bps,
            remaining: pieces.len(),
            pieces,
            bytes,
            next_index: 0,
            next_send: now,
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
            || !matches!(event.pieces[header.index], SentPiece::Sent(_))
        {
            return false;
        }
        event.pieces[header.index] = SentPiece::Acked;
        event.remaining -= 1;
        event.last_ack = now;
        true
    }

    pub(super) fn tick(&mut self, now: Instant, mut send: impl FnMut(Packet)) {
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
        let mut budget = MAX_SEND_PER_PEER_TICK;
        let mut ready = self.sending.len();
        while budget > 0 && ready > 0 {
            let Some(mut event) = self.sending.pop_front() else {
                break;
            };
            if let Some(packet) = event.next_packet(now) {
                send(packet);
                budget -= 1;
                ready = self.sending.len() + 1;
            } else {
                ready -= 1;
            }
            self.sending.push_back(event);
        }
    }
}

#[derive(Clone, Copy)]
enum SentPiece {
    Pending,
    Sent(Instant),
    Acked,
}

struct Sending {
    id: u64,
    bytes: Arc<[u8]>,
    bps: u32,
    pieces: Vec<SentPiece>,
    remaining: usize,
    next_index: usize,
    next_send: Instant,
    last_ack: Instant,
}

impl Sending {
    fn fragment_duration(&self, len: usize) -> Duration {
        Duration::from_secs_f64(len as f64 / f64::from(self.bps))
    }

    fn expired(&self, now: Instant) -> bool {
        let grace = ENTRY_LIFETIME.max(2 * self.fragment_duration(Version::V2.fragment_size()));
        now.duration_since(self.last_ack) >= grace
    }

    fn next_packet(&mut self, now: Instant) -> Option<Packet> {
        if now < self.next_send {
            return None;
        }
        let count = self.pieces.len();
        let index = (0..count)
            .map(|offset| (self.next_index + offset) % count)
            .find(|&index| match self.pieces[index] {
                SentPiece::Pending => true,
                SentPiece::Sent(last) => now.duration_since(last) >= RETRY_DELAY,
                SentPiece::Acked => false,
            })?;
        let version = Version::V2;
        let offset = index * version.fragment_size();
        let data = &self.bytes[offset..(offset + version.fragment_size()).min(self.bytes.len())];
        let header = Header {
            key: TransferKey {
                version,
                id: self.id,
            },
            index,
            count,
        };
        self.pieces[index] = SentPiece::Sent(now);
        self.next_index = (index + 1) % count;
        self.next_send =
            self.next_send.max(now - MAX_SEND_CATCHUP) + self.fragment_duration(data.len());
        Some(header.packet(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let packet = [
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00, 0x00, 0x00, 0x00, 0x40, 0x50,
            0x00, 0x26, 0x10, 0x09, 0x00,
        ];
        let Receive::Data { ack, complete } = peer.receive(Version::Legacy, &packet, now) else {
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
            peer.receive(Version::Legacy, &packet, now),
            Receive::Data { complete: None, .. }
        ));
        assert!(matches!(
            peer.receive(Version::Legacy, &packet[..18], now),
            Receive::Ignored
        ));
    }

    #[test]
    fn reserves_complete_transfers_and_reclaims_expired_capacity() {
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let count = MAX_EVENT_BYTES.div_ceil(Version::V2.fragment_size());
        for id in 0..2 {
            let packet = v2(id, count - 1, count, b"a");
            assert!(matches!(
                peer.receive(Version::V2, &packet.data()[4..], now),
                Receive::Data { complete: None, .. }
            ));
        }
        let another = v2(2, 0, 1, b"\x01\0a\x90");
        assert!(matches!(
            peer.receive(Version::V2, &another.data()[4..], now),
            Receive::Ignored
        ));
        let expired = now + ENTRY_LIFETIME;
        peer.tick(expired, |_| panic!("there are no outbound transfers"));
        assert_eq!(peer.pending_bytes, 0);
        assert!(matches!(
            peer.receive(Version::V2, &another.data()[4..], expired),
            Receive::Data {
                complete: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn sends_at_the_requested_rate_and_retries_only_the_unacknowledged_fragment() {
        let mut peer = LatentPeer::default();
        let now = Instant::now();
        let payload = vec![b'x'; 3000];
        peer.enqueue(9, outgoing_payload(b"test", &payload), 2047, now);
        let mut packets = Vec::new();
        peer.tick(now, |packet| packets.push(packet));
        assert_eq!(packets.len(), 1);
        let (header, data) = Header::read(Version::V2, &packets[0].data()[4..]).unwrap();
        assert_eq!((header.key.id, header.index, header.count), (9, 0, 2));
        assert_eq!(&data[..6], b"\x04\0test");

        let unsent_ack = v2(9, 1, 2, &[]);
        peer.receive(Version::V2, &unsent_ack.data()[4..], now);
        let first_ack = v2(9, 0, 2, &[]);
        peer.receive(Version::V2, &first_ack.data()[4..], now);
        peer.tick(now + Duration::from_millis(999), |_| {
            panic!("second fragment was sent too soon")
        });
        peer.tick(now + Duration::from_secs(1), |packet| packets.push(packet));
        assert_eq!(packets.len(), 2);
        let (header, data) = Header::read(Version::V2, &packets[1].data()[4..]).unwrap();
        assert_eq!((header.index, data.len()), (1, 959));
        peer.tick(now + Duration::from_millis(1500), |packet| {
            packets.push(packet)
        });
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[1].data(), packets[2].data());
        peer.receive(
            Version::V2,
            &unsent_ack.data()[4..],
            now + Duration::from_millis(1500),
        );
        peer.tick(now + Duration::from_secs(2), |_| {
            panic!("transfer is complete")
        });
        assert!(peer.sending.is_empty());
    }
}
