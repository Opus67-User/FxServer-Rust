use std::{fs::File, io::Read, path::Path};

use anyhow::{Context, Result, ensure};
use lz4_flex::block::{compress, decompress_into_with_dict};
use sha2::{Digest, Sha256};

use crate::{
    config::{SharedStartupState, StartupState},
    hash::rage_hash,
};

use super::rdr3;

const MAX_BLOCK_SIZE: usize = 16_384;
const MAX_PAYLOAD_SIZE: usize = 4_095;
const DICTIONARY_SIZE: usize = 65_536;
const DICTIONARY_SHA256: [u8; 32] = [
    0xe3, 0xd8, 0xf7, 0x7b, 0x3e, 0x90, 0xbb, 0x47, 0x59, 0x10, 0xb7, 0x4f, 0xea, 0xa6, 0x31, 0x5d,
    0xb4, 0xa3, 0x9b, 0x2b, 0xb1, 0x3a, 0xdf, 0xd4, 0x58, 0x5c, 0x63, 0x2d, 0x4c, 0x0d, 0xfd, 0xd6,
];
const MAX_FRAME: u64 = u64::MAX >> 8;
const MAX_FRAGMENTS: usize = 127;
const CLONE_FRAGMENT_BITS: usize = 1050 * 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::server) enum WireFormat {
    #[default]
    Standard,
    Extended,
    Rdr3,
}

impl WireFormat {
    pub(super) fn for_game(state: &SharedStartupState, extended_ids: bool) -> Self {
        if StartupState::read(state).game_name() == "rdr3" {
            Self::Rdr3
        } else if extended_ids {
            Self::Extended
        } else {
            Self::Standard
        }
    }

    pub(super) fn extended_ids(self) -> bool {
        self == Self::Extended
    }

    pub(super) fn id_width(self) -> usize {
        id_width(self.extended_ids())
    }

    fn type_width(self) -> usize {
        if self == Self::Rdr3 { 5 } else { 4 }
    }

    pub(super) fn read_type(self, wire: u8) -> u8 {
        if self == Self::Rdr3 {
            rdr3::entity_type(wire)
        } else {
            wire
        }
    }

    pub(super) fn wire_type(self, entity_type: u8) -> u8 {
        if self == Self::Rdr3 {
            rdr3::wire_type(entity_type)
        } else {
            entity_type
        }
    }
}

pub(in crate::server) struct Dictionary(Vec<u8>);

impl Dictionary {
    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self(vec![0; DICTIONARY_SIZE])
    }

    pub(in crate::server) fn load(path: &Path) -> Result<Self> {
        let mut bytes = Vec::with_capacity(DICTIONARY_SIZE);
        File::open(path)
            .with_context(|| format!("could not open OneSync dictionary {}", path.display()))?
            .take(DICTIONARY_SIZE as u64 + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("could not read OneSync dictionary {}", path.display()))?;
        ensure!(
            bytes.len() == DICTIONARY_SIZE
                && Sha256::digest(&bytes).as_slice() == DICTIONARY_SHA256,
            "OneSync dictionary does not match the GTA V reference"
        );
        Ok(Self(bytes))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ClientPacket {
    Clones(Vec<ClientClone>),
    Acks(Vec<Ack>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ClientClone {
    Create {
        object_id: u16,
        uniqifier: u16,
        creation_token: u32,
        entity_type: u8,
        payload: Vec<u8>,
    },
    Sync {
        object_id: u16,
        uniqifier: u16,
        payload: Vec<u8>,
    },
    Remove {
        object_id: u16,
        uniqifier: u16,
    },
    Takeover {
        object_id: u16,
        client_id: u16,
    },
    Timestamp(u32),
    Frame(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ack {
    Create { object_id: u16, uniqifier: u16 },
    Sync { object_id: u16, uniqifier: u16 },
    Remove { object_id: u16, uniqifier: u16 },
    Timestamp(u32),
}

pub(super) enum ServerClone<'a> {
    Create {
        object_id: u16,
        client_id: u16,
        uniqifier: u16,
        entity_type: u8,
        creation_token: u32,
        dependent_frame: u64,
        timestamp: u32,
        payload: &'a [u8],
    },
    Sync {
        object_id: u16,
        client_id: u16,
        uniqifier: u16,
        dependent_frame: u64,
        timestamp: u32,
        payload: &'a [u8],
    },
    Remove {
        object_id: u16,
        uniqifier: u16,
        still_alive: bool,
    },
    Timestamp(u64),
}

pub(super) fn decode_client(
    packet: &[u8],
    format: WireFormat,
    dictionary: &Dictionary,
) -> Option<ClientPacket> {
    let (kind, compressed) = packet.split_at_checked(4)?;
    let kind = u32::from_le_bytes(kind.try_into().ok()?);
    let is_clones = kind == packet_type("netclones");
    if !is_clones && kind != packet_type("netacks") {
        return None;
    }
    let mut buffer = [0; MAX_BLOCK_SIZE];
    let length = decompress_into_with_dict(compressed, &mut buffer, &dictionary.0).ok()?;
    let bits = BitReader::new(&buffer[..length]);
    let id_width = format.id_width();
    if is_clones {
        decode_clones(bits, format).map(ClientPacket::Clones)
    } else {
        decode_acks(bits, id_width).map(ClientPacket::Acks)
    }
}

fn decode_clones(mut bits: BitReader<'_>, format: WireFormat) -> Option<Vec<ClientClone>> {
    let id_width = format.id_width();
    let mut records = Vec::new();
    loop {
        let record = match bits.read(3)? {
            1 => ClientClone::Create {
                uniqifier: bits.read(16)? as u16,
                object_id: bits.read(id_width)? as u16,
                creation_token: bits.read(32)? as u32,
                entity_type: format.read_type(bits.read(format.type_width())? as u8),
                payload: bits.payload()?,
            },
            2 => ClientClone::Sync {
                uniqifier: bits.read(16)? as u16,
                object_id: bits.read(id_width)? as u16,
                payload: bits.payload()?,
            },
            3 => ClientClone::Remove {
                object_id: bits.read(id_width)? as u16,
                uniqifier: bits.read(16)? as u16,
            },
            4 => ClientClone::Takeover {
                client_id: bits.read(16)? as u16,
                object_id: bits.read(id_width)? as u16,
            },
            5 => ClientClone::Timestamp(bits.read(32)? as u32),
            6 => ClientClone::Frame(bits.read(32)? as u32),
            7 => return Some(records),
            _ => return None,
        };
        records.push(record);
    }
}

fn decode_acks(mut bits: BitReader<'_>, id_width: usize) -> Option<Vec<Ack>> {
    let mut records = Vec::new();
    loop {
        let record = match bits.read(3)? {
            1 => Ack::Create {
                object_id: bits.read(id_width)? as u16,
                uniqifier: bits.read(16)? as u16,
            },
            3 => Ack::Remove {
                object_id: bits.read(id_width)? as u16,
                uniqifier: bits.read(16)? as u16,
            },
            7 => return Some(records),
            _ => return None,
        };
        records.push(record);
    }
}

pub(super) fn encode_clones(
    frame: u64,
    records: &[ServerClone<'_>],
    format: WireFormat,
) -> Option<Vec<Vec<u8>>> {
    if frame == 0 || frame > MAX_FRAME {
        return None;
    }
    let mut fragments = Vec::new();
    let mut bits = BitWriter::default();
    let width = format.id_width();
    for record in records {
        let record_bits = match record {
            ServerClone::Create { payload, .. } => {
                175 + format.type_width() + width + payload.len() * 8
            }
            ServerClone::Sync { payload, .. } => 143 + width + payload.len() * 8,
            ServerClone::Remove { .. } => 20 + width,
            ServerClone::Timestamp(_) => 67,
        };
        if bits.position != 0 && bits.position + record_bits + 3 > CLONE_FRAGMENT_BITS {
            if fragments.len() + 1 == MAX_FRAGMENTS {
                return None;
            }
            let header = (frame << 8) | (((fragments.len() + 1) as u64) << 1);
            fragments.push(encode_packet(
                "msgPackedClones",
                header,
                std::mem::take(&mut bits),
            )?);
        }
        match *record {
            ServerClone::Create {
                object_id,
                client_id,
                uniqifier,
                entity_type,
                creation_token,
                dependent_frame,
                timestamp,
                payload,
            } => {
                bits.write(3, 1)?;
                bits.write(width, object_id.into())?;
                bits.write(16, client_id.into())?;
                bits.write(format.type_width(), format.wire_type(entity_type).into())?;
                bits.write(32, creation_token.into())?;
                bits.write(16, uniqifier.into())?;
                bits.write(64, dependent_frame)?;
                bits.write(32, timestamp.into())?;
                bits.payload(payload)?;
            }
            ServerClone::Sync {
                object_id,
                client_id,
                uniqifier,
                dependent_frame,
                timestamp,
                payload,
            } => {
                bits.write(3, 2)?;
                bits.write(width, object_id.into())?;
                bits.write(16, client_id.into())?;
                bits.write(16, uniqifier.into())?;
                bits.write(64, dependent_frame)?;
                bits.write(32, timestamp.into())?;
                bits.payload(payload)?;
            }
            ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive,
            } => {
                bits.write(3, 3)?;
                bits.write(1, still_alive.into())?;
                bits.write(width, object_id.into())?;
                bits.write(16, uniqifier.into())?;
            }
            ServerClone::Timestamp(timestamp) => {
                bits.write(3, 5)?;
                bits.write(32, u64::from(timestamp as u32))?;
                bits.write(32, timestamp >> 32)?;
            }
        }
    }
    let header = (frame << 8) | (((fragments.len() + 1) as u64) << 1) | 1;
    fragments.push(encode_packet("msgPackedClones", header, bits)?);
    Some(fragments)
}

pub(super) fn encode_acks(frame: Option<u32>, acks: &[Ack], format: WireFormat) -> Option<Vec<u8>> {
    let frame = frame.unwrap_or_default();
    let mut bits = BitWriter::default();
    if frame == 0 {
        let width = format.id_width();
        for ack in acks {
            let (kind, object_id, uniqifier) = match *ack {
                Ack::Create {
                    object_id,
                    uniqifier,
                } => (1, object_id, uniqifier),
                Ack::Sync {
                    object_id,
                    uniqifier,
                } => (2, object_id, uniqifier),
                Ack::Remove {
                    object_id,
                    uniqifier,
                } => (3, object_id, uniqifier),
                Ack::Timestamp(timestamp) => {
                    bits.write(3, 5)?;
                    bits.write(32, timestamp.into())?;
                    continue;
                }
            };
            bits.write(3, kind)?;
            bits.write(width, object_id.into())?;
            bits.write(16, uniqifier.into())?;
        }
    }
    encode_packet("msgPackedAcks", u64::from(frame) << 8, bits)
}

fn encode_packet(name: &str, header: u64, mut bits: BitWriter) -> Option<Vec<u8>> {
    bits.write(3, 7)?;
    let mut packet = Vec::new();
    packet.extend(packet_type(name).to_le_bytes());
    packet.extend(header.to_le_bytes());
    packet.extend(compress(&bits.bytes));
    Some(packet)
}

fn packet_type(name: &str) -> u32 {
    rage_hash(name.bytes())
}

pub(super) fn id_width(large_ids: bool) -> usize {
    if large_ids { 16 } else { 13 }
}

pub(super) struct BitReader<'a> {
    bytes: &'a [u8],
    position: usize,
    zero_fill: bool,
}

impl<'a> BitReader<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            position: 0,
            zero_fill: false,
        }
    }

    pub(super) fn zero_filled(bytes: &'a [u8]) -> Self {
        Self {
            zero_fill: true,
            ..Self::new(bytes)
        }
    }

    pub(super) fn read(&mut self, width: usize) -> Option<u64> {
        let end = self.position.checked_add(width)?;
        if width > 64 {
            return None;
        }
        if end > self.bytes.len().checked_mul(8)? {
            if !self.zero_fill {
                return None;
            }
            self.position = end;
            return Some(0);
        }
        let mut remaining = width;
        let mut value = 0;
        while remaining != 0 {
            let offset = self.position % 8;
            let bits = remaining.min(8 - offset);
            let mask = (1_u64 << bits) - 1;
            let byte = self.bytes[self.position / 8];
            value = (value << bits) | (u64::from(byte >> (8 - offset - bits)) & mask);
            self.position += bits;
            remaining -= bits;
        }
        Some(value)
    }

    fn payload(&mut self) -> Option<Vec<u8>> {
        let length = self.read(12)? as usize;
        if self.position + 8 * length > self.bytes.len() * 8 {
            return None;
        }
        (0..length)
            .map(|_| self.read(8).map(|value| value as u8))
            .collect()
    }
}

#[derive(Default)]
pub(super) struct BitWriter {
    bytes: Vec<u8>,
    position: usize,
}

impl BitWriter {
    pub(super) fn write(&mut self, width: usize, value: u64) -> Option<()> {
        if width > 64
            || (width < 64 && value >> width != 0)
            || self.position.checked_add(width)? > MAX_BLOCK_SIZE * 8
        {
            return None;
        }
        let mut remaining = width;
        while remaining != 0 {
            let offset = self.position % 8;
            let bits = remaining.min(8 - offset);
            let mask = (1_u64 << bits) - 1;
            if offset == 0 {
                self.bytes.push(0);
            }
            let byte = self.bytes.last_mut()?;
            *byte |= (((value >> (remaining - bits)) & mask) as u8) << (8 - offset - bits);
            self.position += bits;
            remaining -= bits;
        }
        Some(())
    }

    fn payload(&mut self, bytes: &[u8]) -> Option<()> {
        if bytes.len() > MAX_PAYLOAD_SIZE {
            return None;
        }
        self.write(12, bytes.len() as u64)?;
        for &byte in bytes {
            self.write(8, byte.into())?;
        }
        Some(())
    }
}

#[cfg(test)]
pub(in crate::server) fn encode_test_clone_bits(fields: &[(usize, u64)]) -> Vec<u8> {
    let mut bits = BitWriter::default();
    for &(width, value) in fields {
        bits.write(width, value).unwrap();
    }
    bits.write(3, 7).unwrap();
    let mut packet = packet_type("netclones").to_le_bytes().to_vec();
    packet.extend(compress(&bits.bytes));
    packet
}

#[cfg(test)]
mod tests {
    use lz4_flex::block::{compress_with_dict, decompress};

    use super::*;

    #[test]
    fn reads_writes_most_significant_bits_across_byte_boundaries() {
        let mut writer = BitWriter::default();
        writer.write(3, 5).unwrap();
        writer.write(12, 0xabc).unwrap();
        writer.write(8, 0x55).unwrap();
        writer.write(1, 1).unwrap();
        assert_eq!(writer.bytes, [0xb5, 0x78, 0xab]);

        let mut reader = BitReader::new(&writer.bytes);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(12), Some(0xabc));
        assert_eq!(reader.read(8), Some(0x55));
        assert_eq!(reader.read(1), Some(1));
        assert_eq!(reader.read(1), None);
    }

    #[test]
    fn decodes_timestamp_frame_and_player_creation_in_wire_order() {
        let mut writer = BitWriter::default();
        writer.write(3, 5).unwrap();
        writer.write(32, 0x0123_4567).unwrap();
        writer.write(3, 6).unwrap();
        writer.write(32, 42).unwrap();
        writer.write(3, 1).unwrap();
        writer.write(16, 0x009d).unwrap();
        writer.write(13, 0x1a54).unwrap();
        writer.write(32, 0x4455_6677).unwrap();
        writer.write(4, 11).unwrap();
        writer.payload(&[0x89, 0x34, 0x78]).unwrap();
        writer.write(3, 3).unwrap();
        writer.write(13, 0x1a54).unwrap();
        writer.write(16, 0x009d).unwrap();
        writer.write(3, 7).unwrap();

        let dictionary = Dictionary::for_test();
        let mut packet = packet_type("netclones").to_le_bytes().to_vec();
        packet.extend(compress_with_dict(&writer.bytes, &dictionary.0));
        assert_eq!(
            decode_client(&packet, WireFormat::Standard, &dictionary),
            Some(ClientPacket::Clones(vec![
                ClientClone::Timestamp(0x0123_4567),
                ClientClone::Frame(42),
                ClientClone::Create {
                    object_id: 0x1a54,
                    uniqifier: 0x009d,
                    creation_token: 0x4455_6677,
                    entity_type: 11,
                    payload: vec![0x89, 0x34, 0x78],
                },
                ClientClone::Remove {
                    object_id: 0x1a54,
                    uniqifier: 0x009d,
                },
            ]))
        );
        packet.pop();
        assert_eq!(
            decode_client(&packet, WireFormat::Standard, &dictionary),
            None
        );
    }

    #[test]
    fn decodes_dictionary_back_references_and_rejects_an_oversized_block() {
        let dictionary = Dictionary(vec![0xff; DICTIONARY_SIZE]);
        let mut packet = packet_type("netacks").to_le_bytes().to_vec();
        packet.extend([0x08, 12, 0, 0x50, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(
            decode_client(&packet, WireFormat::Standard, &dictionary),
            Some(ClientPacket::Acks(Vec::new()))
        );
        let dictionary_without_match = Dictionary(Vec::new());
        assert_eq!(
            decode_client(&packet, WireFormat::Standard, &dictionary_without_match),
            None
        );

        let mut oversized = packet_type("netacks").to_le_bytes().to_vec();
        oversized.extend(compress(&vec![0xff; MAX_BLOCK_SIZE + 1]));
        assert_eq!(
            decode_client(&oversized, WireFormat::Standard, &dictionary),
            None
        );
    }

    #[test]
    fn frames_clone_records_with_server_packet_header() {
        let records = [
            ServerClone::Timestamp(0x1000_2000_3000_4000),
            ServerClone::Create {
                object_id: 11,
                client_id: 27,
                uniqifier: 0xdead,
                entity_type: 11,
                creation_token: 2,
                dependent_frame: 0x10_0000_0001,
                timestamp: 0xaaff_0044,
                payload: &[0x89, 0xab],
            },
            ServerClone::Sync {
                object_id: 11,
                client_id: 27,
                uniqifier: 0xdead,
                dependent_frame: 1,
                timestamp: 0xaaff_0045,
                payload: &[],
            },
            ServerClone::Remove {
                object_id: 11,
                uniqifier: 0xdead,
                still_alive: true,
            },
        ];
        let packets = encode_clones(5, &records, WireFormat::Standard).unwrap();
        assert_eq!(packets.len(), 1);
        let bytes = &packets[0];
        assert_eq!(&bytes[..4], &packet_type("msgPackedClones").to_le_bytes());
        assert_eq!(bytes[4..12], 0x503_u64.to_le_bytes());
        let decompressed = decompress(&bytes[12..], MAX_BLOCK_SIZE).unwrap();
        let mut bits = BitReader::new(&decompressed);
        for (width, field) in [
            (3, 5),
            (32, 0x3000_4000),
            (32, 0x1000_2000),
            (3, 1),
            (13, 11),
            (16, 27),
            (4, 11),
            (32, 2),
            (16, 0xdead),
            (64, 0x10_0000_0001),
            (32, 0xaaff_0044),
            (12, 2),
            (16, 0x89ab),
            (3, 2),
            (13, 11),
            (16, 27),
            (16, 0xdead),
            (64, 1),
            (32, 0xaaff_0045),
            (12, 0),
            (3, 3),
            (1, 1),
            (13, 11),
            (16, 0xdead),
            (3, 7),
        ] {
            assert_eq!(bits.read(width), Some(field));
        }
        assert!(encode_clones(0, &records, WireFormat::Standard).is_none());
        assert!(encode_clones(MAX_FRAME + 1, &records, WireFormat::Standard).is_none());
    }

    #[test]
    fn splits_large_frames_at_record_boundaries_and_marks_the_final_fragment() {
        let payload = [0x9a; 800];
        let oversized = [0x13; 1800];
        let records = [payload.as_slice(), oversized.as_slice(), payload.as_slice()]
            .into_iter()
            .enumerate()
            .map(|(index, payload)| ServerClone::Sync {
                object_id: index as u16 + 1,
                client_id: 7,
                uniqifier: 20,
                dependent_frame: 0,
                timestamp: 30,
                payload,
            })
            .collect::<Vec<_>>();
        let fragments = encode_clones(5, &records, WireFormat::Standard).unwrap();
        assert_eq!(fragments.len(), 3);
        for (index, (bytes, header)) in fragments.iter().zip([0x502_u64, 0x504, 0x507]).enumerate()
        {
            assert_eq!(bytes[4..12], header.to_le_bytes());
            let block = decompress(&bytes[12..], MAX_BLOCK_SIZE).unwrap();
            let mut reader = BitReader::new(&block);
            assert_eq!(reader.read(3), Some(2));
            assert_eq!(reader.read(13), Some(index as u64 + 1));
            assert_eq!(reader.read(16 + 16), Some((7 << 16) | 20));
            assert_eq!(reader.read(64), Some(0));
            assert_eq!(reader.read(32), Some(30));
            let expected = if index == 1 {
                oversized.as_slice()
            } else {
                payload.as_slice()
            };
            assert_eq!(reader.payload().unwrap(), expected);
            assert_eq!(reader.read(3), Some(7));
        }
    }

    #[test]
    fn emits_frame_and_explicit_object_acknowledgements() {
        let acks = [
            Ack::Timestamp(420),
            Ack::Sync {
                object_id: 32767,
                uniqifier: 99,
            },
        ];
        let frame = encode_acks(Some(5), &acks, WireFormat::Extended).unwrap();
        assert_eq!(&frame[..4], &packet_type("msgPackedAcks").to_le_bytes());
        assert_eq!(&frame[4..12], &0x500_u64.to_le_bytes());
        assert_eq!(decompress(&frame[12..], 1).unwrap(), [0xe0]);
        assert!(encode_acks(None, &acks, WireFormat::Standard).is_none());
        let ack = encode_acks(None, &acks, WireFormat::Extended).unwrap();
        assert_eq!(&ack[4..12], &[0; 8]);
        let decoded = decompress(&ack[12..], MAX_BLOCK_SIZE).unwrap();
        let mut bits = BitReader::new(&decoded);
        for (width, field) in [(3, 5), (32, 420), (3, 2), (16, 32767), (16, 99), (3, 7)] {
            assert_eq!(bits.read(width), Some(field));
        }
    }

    #[test]
    fn dictionary_rejects_unpinned_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("dictionary.bin");
        std::fs::write(&path, [0; 8])?;
        assert!(Dictionary::load(&path).is_err());
        std::fs::write(&path, vec![0; DICTIONARY_SIZE])?;
        assert!(Dictionary::load(&path).is_err());
        Ok(())
    }
}
