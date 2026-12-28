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
        (bits.read(id_width)? as i32, bits.read(12)? as i32)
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
    skip_optional(&mut bits, id_width)?;
    bits.read(1)?;
    skip_optional(&mut bits, 5)?;

    let tutorial = bits.read(1)? != 0;
    bits.read(1)?;
    if tutorial {
        bits.read(11)?;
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
    skip_optional(&mut bits, id_width + 2)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::onesync::replication::{BitOutput, NodeData};

    #[test]
    fn optional_targets_keep_the_following_fields_aligned() {
        for id_width in [13, 16] {
            for (spectating, tutorial, locked_on) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
                (true, true, true),
            ] {
                let mut output = BitOutput::default();
                let optional = |output: &mut BitOutput, present: bool, width: usize| {
                    output.write(1, usize::from(present));
                    if present {
                        output.write(width, (1 << width) - 1);
                    }
                };
                output.write(4, 0);
                output.write(6, 5);
                output.write(2, 1);
                output.write(1, 1);
                output.write(id_width, 200);
                output.write(12, 150);
                output.write(4 + 1 + 10 + 2 + 2 + 2, 0);
                optional(&mut output, spectating, id_width);
                output.write(2, 0);
                output.write(2, usize::from(tutorial) << 1);
                if tutorial {
                    output.write(11, 0x7ff);
                }
                output.write(34 + 3 + 1, 0);
                output.write(19, 0);
                output.write(1, 1);
                output.write(2 + 2 + 2 + 9, 0);
                output.write(8, 255);
                output.write(8, 0);
                output.write(1, 0);
                output.write(id_width + 16 + 4, 0);
                optional(&mut output, locked_on, id_width + 2);
                output.write(8, 0);
                output.write(1, 1);
                output.write(10, 1023);
                output.write(2, 0);
                output.write(1, 1);
                let node = NodeData {
                    bits: output.bytes,
                    len: output.offset,
                };
                let state = game_state(node.reader(), id_width).unwrap();
                let protection = state.protection.unwrap();
                assert!(protection.invincible);
                assert_eq!(
                    (
                        protection.team,
                        protection.max_health,
                        protection.max_armour
                    ),
                    (5, 200, 150)
                );
                let modifiers = state.modifiers.unwrap();
                assert_eq!(modifiers.weapon_defense, 2.0);
                assert_eq!(modifiers.weapon_damage, 10.0);
                assert!(modifiers.super_jump);
            }
        }
    }
}
