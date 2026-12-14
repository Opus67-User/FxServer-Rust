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
