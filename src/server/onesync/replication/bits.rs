use super::NodeData;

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

    pub(super) fn remaining(&self) -> usize {
        self.len - self.offset
    }

    pub(super) fn read(&mut self, len: usize) -> Option<usize> {
        if self.remaining() < len {
            return None;
        }
        let mut value = 0;
        for _ in 0..len {
            let bit = self.bytes[self.offset / 8] >> (7 - self.offset % 8) & 1;
            value = (value << 1) | usize::from(bit);
            self.offset += 1;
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
            let source = &reader.bytes[reader.offset / 8..];
            let shift = reader.offset % 8;
            if shift == 0 {
                self.bytes.extend_from_slice(&source[..count]);
            } else {
                self.bytes.extend(
                    source[..=count]
                        .windows(2)
                        .map(|pair| (pair[0] << shift) | (pair[1] >> (8 - shift))),
                );
            }
            reader.offset += count * 8;
            self.offset += count * 8;
        }
        let tail = (len - head) % 8;
        self.write(tail, reader.read(tail)?);
        Some(())
    }

    pub(super) fn write(&mut self, len: usize, value: usize) {
        for shift in (0..len).rev() {
            if self.offset.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.offset / 8] |= (((value >> shift) & 1) as u8) << (7 - self.offset % 8);
            self.offset += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
