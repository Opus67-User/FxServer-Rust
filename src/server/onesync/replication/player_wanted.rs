use super::{super::world::PlayerWanted, Bits};

pub(super) fn read(mut bits: Bits<'_>, mut wanted: PlayerWanted) -> Option<PlayerWanted> {
    wanted.level = bits.read(3)? as u8;
    bits.skip(3)?;
    wanted.fake_level = bits.read(3)? as u8;
    bits.skip(2)?;
    if bits.read(1)? != 0 {
        let xy_scale = 262_143.0_f32.recip() * 27_648.0;
        wanted.centre = [
            bits.read_signed(19)? as f32 * xy_scale,
            bits.read_signed(19)? as f32 * xy_scale,
            bits.read(19)? as f32 * (4416.0 / 524_287.0) - 1700.0,
        ];
        bits.skip(57)?;
        let current = bits.read(32)? as i32;
        let start = bits.read(32)? as i32;
        wanted.duration = if start == 0 {
            0
        } else {
            current.wrapping_sub(start)
        };
    } else {
        wanted.centre = [0.0; 3];
        if wanted.duration != -1 {
            wanted.last_duration = wanted.duration;
            wanted.duration = -1;
        }
    }
    bits.skip(2)?;
    wanted.evading = bits.read(1)? != 0;
    Some(wanted)
}
