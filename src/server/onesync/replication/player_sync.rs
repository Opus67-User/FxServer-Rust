use super::{
    super::world::{CameraFocus, PlayerCamera, PlayerModifiers, PlayerProtection},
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

pub(super) struct GameState {
    pub(super) voice: [f32; 3],
    pub(super) protection: Option<PlayerProtection>,
    pub(super) modifiers: Option<PlayerModifiers>,
}

pub(super) fn game_state(mut bits: Bits<'_>, id_width: usize) -> Option<GameState> {
    bits.skip(4)?;
    let team = bits.read(6)? as i32;
    skip_optional(&mut bits, 8)?;
    let air_drag = if bits.read(1)? == 0 {
        unsigned(&mut bits, 7, 50.0)?
    } else {
        1.0
    };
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
    let modifiers = protection.and_then(|_| modifiers(bits, id_width, air_drag));
    Some(GameState {
        voice,
        protection,
        modifiers,
    })
}

fn modifiers(mut bits: Bits<'_>, id_width: usize, air_drag: f32) -> Option<PlayerModifiers> {
    skip_optional(&mut bits, 3)?;
    if bits.read(1)? != 0 {
        let count = bits.read(2)?;
        bits.skip(count * 67)?;
    }
    bits.skip(2)?;
    skip_optional(&mut bits, 5)?;
    skip_optional(&mut bits, 8)?;
    bits.skip(9)?;
    let weapon_defense = unsigned(&mut bits, 8, 2.0)?;
    let weapon_defense_secondary = unsigned(&mut bits, 8, 2.0)?;
    skip_optional(&mut bits, 57)?;
    bits.skip(id_width + 16)?;
    bits.skip(4)?;
    skip_optional(&mut bits, 3)?;
    bits.skip(8)?;
    let weapon_damage = optional_modifier(&mut bits, 10.0)?;
    let melee_damage = optional_modifier(&mut bits, 100.0)?;
    skip_optional(&mut bits, 10)?;
    Some(PlayerModifiers {
        air_drag,
        weapon_defense,
        weapon_defense_secondary,
        weapon_damage,
        melee_damage,
        super_jump: bits.read(1)? != 0,
    })
}

fn optional_modifier(bits: &mut Bits<'_>, limit: f32) -> Option<f32> {
    if bits.read(1)? != 0 {
        unsigned(bits, 10, limit)
    } else {
        Some(1.0)
    }
}

fn unsigned(bits: &mut Bits<'_>, width: usize, scale: f32) -> Option<f32> {
    Some(bits.read(width)? as f32 * (scale / ((1 << width) - 1) as f32))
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
