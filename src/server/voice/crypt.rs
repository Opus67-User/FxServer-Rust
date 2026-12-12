use aes::{
    Aes128,
    cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use subtle::ConstantTimeEq;

pub(super) struct Crypt {
    cipher: Aes128,
    send: u128,
    receive: u128,
    received: u32,
}

impl Crypt {
    pub(super) fn new(key: [u8; 16], send_nonce: [u8; 16], receive_nonce: [u8; 16]) -> Self {
        Self {
            cipher: Aes128::new(&key.into()),
            send: u128::from_le_bytes(send_nonce),
            receive: u128::from_le_bytes(receive_nonce),
            received: 1,
        }
    }

    pub(super) fn send_nonce(&self) -> [u8; 16] {
        self.send.to_le_bytes()
    }

    pub(super) fn set_receive_nonce(&mut self, nonce: [u8; 16]) {
        self.receive = u128::from_le_bytes(nonce);
        self.received = u32::MAX;
    }

    pub(super) fn seal(&mut self, data: &[u8]) -> Vec<u8> {
        self.send = self.send.wrapping_add(1);
        let mut packet = Vec::with_capacity(data.len() + 4);
        packet.extend_from_slice(&[self.send as u8, 0, 0, 0]);
        packet.extend_from_slice(data);
        let (tag, _) = self.ocb(self.send_nonce(), &mut packet[4..], false);
        packet[1..4].copy_from_slice(&tag[..3]);
        packet
    }

    pub(super) fn open(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let (header, encrypted) = data.split_at_checked(4)?;
        let mut distance = i16::from(header[0]) - i16::from(self.receive as u8);
        if distance > 128 {
            distance -= 256;
        } else if distance < -128 {
            distance += 256;
        }
        let history = match distance {
            1..=128 => self.received.checked_shl(distance as u32).unwrap_or(0) | 1,
            -29..=-1 if self.received & (1 << -distance) == 0 => self.received | (1 << -distance),
            _ => return None,
        };
        let nonce = self.receive.wrapping_add_signed(distance.into());
        let mut plain = encrypted.to_vec();
        let (tag, reserved) = self.ocb(nonce.to_le_bytes(), &mut plain, true);
        if !bool::from(tag[..3].ct_eq(&header[1..])) || reserved {
            return None;
        }
        if distance > 0 {
            self.receive = nonce;
        }
        self.received = history;
        Some(plain)
    }

    fn encrypt(&self, value: u128) -> u128 {
        let mut block = Array::from(value.to_be_bytes());
        self.cipher.encrypt_block(&mut block);
        u128::from_be_bytes(block.into())
    }

    fn ocb(&self, nonce: [u8; 16], data: &mut [u8], decrypt: bool) -> ([u8; 16], bool) {
        let mut offset = self.encrypt(u128::from_be_bytes(nonce));
        let mut checksum = 0;
        let split = data.len().saturating_sub(1) / 16 * 16;
        let (blocks, tail) = data.split_at_mut(split);
        let blocks = blocks.as_chunks_mut::<16>().0;
        if !decrypt
            && let Some(last) = blocks.last_mut()
            && last[..15] == [0; 15]
        {
            last[0] ^= 1;
        }
        for block in blocks {
            offset = double(offset);
            let input = u128::from_be_bytes(*block) ^ offset;
            if decrypt {
                let mut value = Array::from(input.to_be_bytes());
                self.cipher.decrypt_block(&mut value);
                let plain = u128::from_be_bytes(value.into()) ^ offset;
                checksum ^= plain;
                *block = plain.to_be_bytes();
            } else {
                checksum ^= u128::from_be_bytes(*block);
                *block = (self.encrypt(input) ^ offset).to_be_bytes();
            }
        }
        offset = double(offset);
        let mut padded = self
            .encrypt(offset ^ (tail.len() as u128 * 8))
            .to_be_bytes();
        for (byte, pad) in tail.iter_mut().zip(&mut padded) {
            let input = *byte;
            *byte ^= *pad;
            *pad = if decrypt { *byte } else { input };
        }
        let reserved = bool::from(padded[..15].ct_eq(&offset.to_be_bytes()[..15]));
        checksum ^= u128::from_be_bytes(padded);
        let tag = self.encrypt(checksum ^ offset ^ double(offset));
        (tag.to_be_bytes(), reserved)
    }
}

fn double(value: u128) -> u128 {
    (value << 1) ^ ((value >> 127) * 0x87)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mumble_ocb2_vectors() {
        let key = std::array::from_fn(|i| i as u8);
        let crypt = Crypt::new(key, key, key);
        let (tag, _) = crypt.ocb(key, &mut [], false);
        assert_eq!(u128::from_be_bytes(tag), 0xbf3108130773ad5ec70ec69e7875a7b0);
        let plain = std::array::from_fn::<_, 40, _>(|i| i as u8);
        let mut data = plain;
        let (tag, _) = crypt.ocb(key, &mut data, false);
        assert_eq!(u128::from_be_bytes(tag), 0x9db0cdf880f73e3e10d4eb3217766688);
        assert_eq!(
            data,
            [
                0xf7, 0x5d, 0x6b, 0xc8, 0xb4, 0xdc, 0x8d, 0x66, 0xb8, 0x36, 0xa2, 0xb0, 0x8b, 0x32,
                0xa6, 0x36, 0x9f, 0x1c, 0xd3, 0xc5, 0x22, 0x8d, 0x79, 0xfd, 0x6c, 0x26, 0x7f, 0x5f,
                0x6a, 0xa7, 0xb2, 0x31, 0xc7, 0xdf, 0xb9, 0xd5, 0x99, 0x51, 0xae, 0x9c
            ]
        );
        let initial = (u128::from_le_bytes(key) - 1).to_le_bytes();
        let mut transport = Crypt::new(key, initial, initial);
        let packet = transport.seal(&plain);
        assert_eq!(&packet[..4], &[0, 0x9d, 0xb0, 0xcd]);
        assert_eq!(&packet[4..], &data);
        assert_eq!(transport.open(&packet).as_deref(), Some(plain.as_slice()));
        assert_eq!(crypt.ocb(key, &mut data, true), (tag, false));
        assert_eq!(data, plain);
    }

    #[test]
    fn protects_reserved_ocb_blocks_during_silence() {
        let mut crypt = Crypt::new([1; 16], [2; 16], [2; 16]);
        let mut silence = [0; 33];
        silence[0] = 0x80;
        let packet = crypt.seal(&silence);
        silence[16] = 1;
        assert_eq!(crypt.open(&packet).as_deref(), Some(silence.as_slice()));
    }

    #[test]
    fn packet_lengths_wrap_and_resync() {
        let mut crypt = Crypt::new([1; 16], [255; 16], [255; 16]);
        for len in 0..=512 {
            let data = vec![42; len];
            let packet = crypt.seal(&data);
            assert_eq!(packet[0], len as u8);
            assert_eq!(crypt.open(&packet), Some(data));
        }
        for _ in 0..256 {
            crypt.seal(b"lost");
        }
        let packet = crypt.seal(b"late");
        assert_eq!(crypt.open(&packet), None);
        crypt.set_receive_nonce(crypt.send_nonce());
        let packet = crypt.seal(b"ok");
        assert_eq!(crypt.open(&packet).as_deref(), Some(b"ok".as_slice()));
    }

    #[test]
    fn reordering_across_wrap_rejects_replays_and_old_packets() {
        let mut crypt = Crypt::new([1; 16], [250; 16], [250; 16]);
        let packets: Vec<_> = (0..32).map(|i| crypt.seal(&[i])).collect();
        for i in (0..32).rev() {
            assert_eq!(crypt.open(&packets[i]), (i >= 2).then_some(vec![i as u8]));
            assert_eq!(crypt.open(&packets[i]), None);
        }
        let packet = crypt.seal(&[32]);
        assert_eq!(crypt.open(&packet), Some(vec![32]));
    }

    #[test]
    fn altered_packets_do_not_advance_the_nonce() {
        let mut crypt = Crypt::new([1; 16], [2; 16], [2; 16]);
        let packet = crypt.seal(&[3; 48]);
        for i in 0..packet.len() {
            assert_eq!(crypt.open(&packet[..i]), None);
            let mut corrupted = packet.clone();
            corrupted[i] ^= 1;
            assert_eq!(crypt.open(&corrupted), None);
        }
        assert_eq!(crypt.open(&packet), Some(vec![3; 48]));
    }
}
