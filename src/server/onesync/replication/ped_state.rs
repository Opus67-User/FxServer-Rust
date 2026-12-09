use super::Bits;

pub(super) struct GameState {
    pub(super) action_mode: bool,
    pub(super) handcuffed: bool,
    pub(super) weapon: u32,
    pub(super) flashlight: bool,
}

pub(super) fn vehicle(bits: &mut Bits<'_>, id_width: usize) -> Option<Option<(u16, Option<u8>)>> {
    read_weapon(bits)?;
    read_vehicle(bits, id_width)
}

fn read_weapon(bits: &mut Bits<'_>) -> Option<u32> {
    bits.read(15)?;
    if bits.read(1)? != 0 {
        let weapon = bits.read(32)? as u32;
        bits.read(3)?;
        Some(weapon)
    } else {
        Some(0)
    }
}

fn read_vehicle(bits: &mut Bits<'_>, id_width: usize) -> Option<Option<(u16, Option<u8>)>> {
    bits.read(6)?;
    skip_optional(bits, 5)?;
    for _ in 0..bits.read(4)? {
        bits.read(32)?;
        skip_optional(bits, 5)?;
    }
    for _ in 0..bits.read(2)? {
        bits.read(32)?;
    }
    if bits.read(1)? == 0 {
        return Some(None);
    }
    let vehicle = bits.read(id_width)? as u16;
    let seat = if bits.read(1)? != 0 {
        Some(bits.read(5)? as u8)
    } else {
        None
    };
    Some((vehicle != 0).then_some((vehicle, seat)))
}

pub(super) fn game_state(mut bits: Bits<'_>, id_width: usize) -> Option<GameState> {
    let weapon = read_weapon(&mut bits)?;
    read_vehicle(&mut bits, id_width)?;
    skip_optional(&mut bits, 1)?;
    let handcuffed = if bits.read(1)? != 0 {
        bits.read(id_width)?;
        let handcuffed = bits.read(1)? != 0;
        bits.read(4)?;
        handcuffed
    } else {
        false
    };
    let flashlight = bits.read(1)? != 0;
    let action_mode = bits.read(1)? != 0;
    let stealth_mode = bits.read(1)? != 0;
    if action_mode || stealth_mode {
        bits.read(32)?;
    }
    bits.read(2)?;
    Some(GameState {
        action_mode,
        handcuffed,
        weapon,
        flashlight,
    })
}

pub(super) fn movement(mut bits: Bits<'_>) -> Option<[bool; 3]> {
    bits.read(32)?;
    if bits.read(1)? != 0 {
        return Some([false; 3]);
    }
    bits.read(41)?;
    let stealth = bits.read(1)? != 0;
    let strafing = bits.read(1)? != 0;
    let ragdoll = bits.read(1)? != 0;
    bits.read(2)?;
    Some([stealth, strafing, ragdoll])
}

fn skip_optional(bits: &mut Bits<'_>, width: usize) -> Option<()> {
    if bits.read(1)? != 0 {
        bits.read(width)?;
    }
    Some(())
}
