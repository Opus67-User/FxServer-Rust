use super::{
    super::world::{CameraFocus, PlayerCamera, PlayerProtection},
    Bits,
};

pub(super) fn camera(mut bits: Bits<'_>) -> Option<PlayerCamera> {
    let focus = if bits.read(1)? != 0 {
        bits.read(1)?;
        CameraFocus::Absolute(world_position(&mut bits)?)
    } else {
        let offset = bits.read(1)? != 0;
        bits.read(1)?;
        if offset {
            CameraFocus::Offset([
                signed(&mut bits, 19, 16_000.0)?,
                signed(&mut bits, 19, 16_000.0)?,
                signed(&mut bits, 19, 16_000.0)?,
            ])
        } else {
            CameraFocus::Player
        }
    };
    let rotation = [
        signed(&mut bits, 10, std::f32::consts::TAU)?,
        0.0,
        signed(&mut bits, 10, std::f32::consts::TAU)?,
    ];
    Some(PlayerCamera { rotation, focus })
}

pub(super) fn game_state(mut bits: Bits<'_>) -> Option<([f32; 3], Option<PlayerProtection>)> {
    bits.skip(4)?;
    let team = bits.read(6)? as i32;
    skip_optional(&mut bits, 8)?;
    if bits.read(1)? == 0 {
        bits.read(7)?;
    }
    let (max_health, max_armour) = if bits.read(1)? != 0 {
        (bits.read(16)? as i32, bits.read(12)? as i32)
    } else {
        (100, 100)
    };

    bits.read(4)?;
    let extra_proof_flags = bits.read(1)? != 0;
    bits.read(10)?;
    if extra_proof_flags {
        bits.read(7)?;
    }
    bits.read(2)?;
    skip_optional(&mut bits, 32)?;
    skip_optional(&mut bits, 32)?;

    bits.read(2)?;
    skip_optional(&mut bits, 1)?;
    bits.read(1)?;
    skip_optional(&mut bits, 5)?;

    let tutorial = bits.read(1)? != 0;
    bits.read(1)?;
    if tutorial {
        bits.read(10)?;
    }
    bits.read(34)?;
    skip_optional(&mut bits, 16)?;
    skip_optional(&mut bits, 5)?;
    skip_optional(&mut bits, 32)?;

    let voice = if bits.read(1)? == 0 {
        [0.0; 3]
    } else {
        world_position(&mut bits)?
    };
    let protection = bits
        .skip(19)
        .and_then(|_| bits.read(1))
        .map(|invincible| PlayerProtection {
            invincible: invincible != 0,
            max_armour,
            max_health,
            team,
        });
    Some((voice, protection))
}

fn skip_optional(bits: &mut Bits<'_>, width: usize) -> Option<()> {
    if bits.read(1)? != 0 {
        bits.read(width)?;
    }
    Some(())
}

fn world_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    Some([
        signed(bits, 19, 27_648.0)?,
        signed(bits, 19, 27_648.0)?,
        bits.read(19)? as f32 * (4416.0 / 524_287.0) - 1700.0,
    ])
}

fn signed(bits: &mut Bits<'_>, width: usize, scale: f32) -> Option<f32> {
    let maximum = ((1 << (width - 1)) - 1) as f32;
    Some(bits.read_signed(width)? as f32 * (maximum.recip() * scale))
}
