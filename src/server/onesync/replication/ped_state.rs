use super::Bits;

pub(super) fn vehicle(bits: &mut Bits<'_>, id_width: usize) -> Option<Option<(u16, Option<u8>)>> {
    bits.read(15)?;
    skip_optional(bits, 35)?;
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

pub(super) fn game_state(mut bits: Bits<'_>, id_width: usize) -> Option<[bool; 2]> {
    vehicle(&mut bits, id_width)?;
    skip_optional(&mut bits, 1)?;
    let handcuffed = if bits.read(1)? != 0 {
        bits.read(id_width)?;
        let handcuffed = bits.read(1)? != 0;
        bits.read(4)?;
        handcuffed
    } else {
        false
    };
    bits.read(1)?;
    let action_mode = bits.read(1)? != 0;
    let stealth_mode = bits.read(1)? != 0;
    if action_mode || stealth_mode {
        bits.read(32)?;
    }
    bits.read(2)?;
    Some([action_mode, handcuffed])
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
