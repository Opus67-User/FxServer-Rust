use super::{NodeData, codec};

pub(super) struct Bits<'a> {
    bytes: &'a [u8],
    offset: usize,
    len: usize,
}

impl<'a> Bits<'a> {
    pub(super) fn skip(&mut self, width: usize) -> Option<()> {
        if width > self.remaining() {
            return None;
        }
        self.offset += width;
        Some(())
    }

    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            len: bytes.len() * 8,
        }
    }

    pub(super) fn position(&self) -> usize {
        self.offset
    }

    pub(super) fn remaining(&self) -> usize {
        self.len - self.offset
    }

    pub(super) fn read(&mut self, len: usize) -> Option<usize> {
        if self.remaining() < len {
            return None;
        }
        let mut value = 0;
        let mut remaining = len;
        while remaining != 0 {
            let start = self.offset % 8;
            let count = remaining.min(8 - start);
            let byte = usize::from(self.bytes[self.offset / 8]) >> (8 - start - count);
            value = (value << count) | (byte & ((1 << count) - 1));
            self.offset += count;
            remaining -= count;
        }
        Some(value)
    }

    pub(super) fn velocity(&mut self, width: usize, scale: f32) -> Option<[f32; 3]> {
        let mut velocity = [0.0; 3];
        for component in &mut velocity {
            *component = self.read_signed(width)? as f32 * scale;
        }
        Some(velocity)
    }

    pub(super) fn read_signed(&mut self, width: usize) -> Option<i32> {
        let negative = self.read(1)? != 0;
        let magnitude = self.read(width - 1)? as i32;
        Some(if negative { -magnitude } else { magnitude })
    }
}

impl NodeData {
    pub(super) fn reader(&self) -> Bits<'_> {
        Bits {
            bytes: &self.bits,
            offset: 0,
            len: self.len,
        }
    }
}

#[derive(Default)]
pub(super) struct BitOutput {
    pub(super) bytes: Vec<u8>,
    pub(super) offset: usize,
}

impl BitOutput {
    pub(super) fn copy_from(&mut self, reader: &mut Bits<'_>, len: usize) -> Option<()> {
        if reader.remaining() < len {
            return None;
        }
        let head = (self.offset.next_multiple_of(8) - self.offset).min(len);
        self.write(head, reader.read(head)?);
        let count = (len - head) / 8;
        if count > 0 {
            codec::extend_from_bits(&mut self.bytes, reader.bytes, reader.offset, count);
            reader.offset += count * 8;
            self.offset += count * 8;
        }
        let tail = (len - head) % 8;
        self.write(tail, reader.read(tail)?);
        Some(())
    }

    pub(super) fn write(&mut self, len: usize, value: usize) {
        let mut remaining = len;
        while remaining != 0 {
            let start = self.offset % 8;
            let count = remaining.min(8 - start);
            if start == 0 {
                self.bytes.push(0);
            }
            remaining -= count;
            let bits = (value >> remaining) & ((1 << count) - 1);
            self.bytes[self.offset / 8] |= (bits << (8 - start - count)) as u8;
            self.offset += count;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_their_bits_at_every_alignment() {
        for prefix in 0..8 {
            for len in 0..=64 {
                let value = 0x9e37_79b9_7f4a_7c15_usize
                    .checked_shr(64 - len as u32)
                    .unwrap_or_default();
                let mut output = BitOutput::default();
                output.write(prefix, 0x55);
                output.write(len, value);
                output.write(3, 5);
                assert_eq!(output.bytes.len(), (prefix + len + 3).div_ceil(8));
                let mut bits = Bits::new(&output.bytes);
                assert_eq!(bits.read(prefix), Some(0x55 & ((1 << prefix) - 1)));
                assert_eq!(bits.read(len), Some(value));
                assert_eq!(bits.read(3), Some(5));
            }
        }
    }

    #[test]
    fn bulk_copy_matches_individual_bits_at_every_alignment() {
        let source: Vec<_> = (0..520).map(|n| (n * 71 + 173) as u8).collect();
        for start in 0..8 {
            for prefix in 0..8 {
                for len in [0, 1, 7, 8, 9, 13, 16, 29, 4093] {
                    let mut reader = Bits::new(&source);
                    reader.skip(start).unwrap();
                    let mut actual = BitOutput::default();
                    actual.write(prefix, 0xab);
                    actual.copy_from(&mut reader, len).unwrap();
                    assert_eq!(reader.offset, start + len);
                    let mut expected = BitOutput::default();
                    expected.write(prefix, 0xab);
                    let mut reference = Bits::new(&source);
                    reference.skip(start).unwrap();
                    for _ in 0..len {
                        expected.write(1, reference.read(1).unwrap());
                    }
                    let truncated = reader.remaining() + 1;
                    assert!(actual.copy_from(&mut reader, truncated).is_none());
                    assert_eq!(reader.offset, start + len);
                    assert_eq!(actual.offset, expected.offset);
                    assert_eq!(actual.bytes, expected.bytes);
                }
            }
        }
    }
}
