use super::*;

const FIRST: u32 = u32::MAX - 15;

#[derive(Default)]
pub(super) struct MovementAcks {
    pub(super) unique: u64,
    pub(super) duplicates: u64,
    pub(super) unexpected: u64,
    pub(super) unnumbered: u64,
}

impl MovementAcks {
    pub(super) fn matched(&self) -> u64 {
        self.unique + self.unnumbered
    }

    pub(super) fn gaps(&self, sent: u64) -> u64 {
        sent - self.unique
    }
}

pub(super) struct PeerFrames {
    seen: Option<Vec<u64>>,
    sent: u32,
}

impl PeerFrames {
    pub(super) fn new(numbered: bool) -> Self {
        Self {
            seen: numbered.then(Vec::new),
            sent: 0,
        }
    }

    pub(super) fn warmup(&self) -> Option<u32> {
        self.seen.as_ref().map(|_| FIRST - 1)
    }

    pub(super) fn next_frame(&mut self) -> Option<u32> {
        let seen = self.seen.as_mut()?;
        if self.sent.is_multiple_of(64) {
            seen.push(0);
        }
        let frame = FIRST.wrapping_add(self.sent);
        self.sent += 1;
        Some(frame)
    }

    pub(super) fn receive(
        &mut self,
        data: &[u8],
        object_id: u64,
        totals: &mut MovementAcks,
    ) -> Result<()> {
        let (header, payload) = data.split_at_checked(8).context("short movement ACK")?;
        let header = u64::from_le_bytes(header.try_into()?);
        ensure!(header & 255 == 0, "unexpected movement ACK flags");
        let frame = u32::try_from(header >> 8)?;
        let mut buffer = [0; 5];
        let size = lz4_flex::block::decompress_into(payload, &mut buffer)?;
        let bits = &buffer[..size];
        if frame != 0 {
            ensure!(bits == [0xe0], "invalid numbered movement ACK");
        } else if bits != packed_bits(&[(3, 2), (16, object_id), (16, 14), (3, 7)]) {
            if bits != packed_bits(&[(3, 1), (16, object_id), (16, 14), (3, 7)]) {
                totals.unexpected += 1;
            }
            return Ok(());
        }
        let Some(seen) = &mut self.seen else {
            if frame == 0 {
                totals.unnumbered += 1;
            } else {
                totals.unexpected += 1;
            }
            return Ok(());
        };
        let index = frame.wrapping_sub(FIRST);
        if index >= self.sent {
            if frame != FIRST - 1 {
                totals.unexpected += 1;
            }
            return Ok(());
        }
        let word = &mut seen[index as usize / 64];
        let mask = 1 << (index % 64);
        if *word & mask == 0 {
            *word |= mask;
            totals.unique += 1;
        } else {
            totals.duplicates += 1;
        }
        Ok(())
    }
}

fn ack(frame: u32, bits: &[u8]) -> Vec<u8> {
    let mut packet = (u64::from(frame) << 8).to_le_bytes().to_vec();
    packet.extend(lz4_flex::block::compress(bits));
    packet
}

#[test]
fn movement_stays_unreliable_across_wrap() -> Result<()> {
    for frame in [None, Some(u32::MAX), Some(0), Some(1)] {
        let (packet, kind) = route_packet(Route::Movement(frame), vec![(3, 2)]);
        assert_eq!(kind, PacketKind::Unreliable { sequenced: true });
        let bits = lz4_flex::block::decompress(&packet[12..], 16)?;
        let expected = match frame {
            Some(n) => packed_bits(&[(3, 6), (32, n.into()), (3, 2), (3, 7)]),
            None => packed_bits(&[(3, 2), (3, 7)]),
        };
        assert_eq!(bits, expected);
    }
    Ok(())
}

#[test]
fn duplicates_cannot_fill_missing_peer_frames() -> Result<()> {
    let mut totals = MovementAcks::default();
    let mut left = PeerFrames::new(true);
    let mut right = PeerFrames::new(true);
    for expected in FIRST..=u32::MAX {
        assert_eq!(left.next_frame(), Some(expected));
        assert_eq!(right.next_frame(), Some(expected));
        left.receive(&ack(expected, &[0xe0]), 8, &mut totals)?;
        if expected != u32::MAX {
            right.receive(&ack(expected, &[0xe0]), 9, &mut totals)?;
        }
    }
    left.receive(&ack(u32::MAX, &[0xe0]), 8, &mut totals)?;
    assert_eq!(totals.unique, 31);
    assert_eq!(totals.duplicates, 1);
    assert_eq!(totals.gaps(32), 1);
    assert_eq!(left.next_frame(), Some(0));
    assert_eq!(left.next_frame(), Some(1));
    left.receive(&ack(1, &[0xe0]), 8, &mut totals)?;
    left.receive(&ack(2, &[0xe0]), 8, &mut totals)?;
    let zero = ack(0, &packed_bits(&[(3, 2), (16, 8), (16, 14), (3, 7)]));
    right.receive(&zero, 9, &mut totals)?;
    left.receive(&ack(0, &[0xe0]), 8, &mut totals)?;
    left.receive(&zero, 8, &mut totals)?;
    left.receive(&zero, 8, &mut totals)?;
    assert_eq!(totals.unexpected, 3);
    assert_eq!(totals.unique, 33);
    assert_eq!(totals.duplicates, 2);
    assert_eq!(totals.gaps(34), 1);
    right.receive(&ack(u32::MAX, &[0xe0]), 9, &mut totals)?;
    assert_eq!(totals.gaps(34), 0);
    Ok(())
}

#[test]
fn control_counts_only_explicit_movement_acks() -> Result<()> {
    let mut totals = MovementAcks::default();
    let mut peer = PeerFrames::new(false);
    assert_eq!(peer.next_frame(), None);
    for kind in [1, 2, 2] {
        let bits = packed_bits(&[(3, kind), (16, 8), (16, 14), (3, 7)]);
        peer.receive(&ack(0, &bits), 8, &mut totals)?;
    }
    assert_eq!(totals.unnumbered, 2);
    assert_eq!(totals.unique, 0);
    Ok(())
}
