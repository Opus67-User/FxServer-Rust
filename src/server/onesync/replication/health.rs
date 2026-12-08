use super::{Bits, Health};
use crate::server::onesync::world::HeliHealth;

pub(super) fn ped(mut bits: Bits<'_>, previous: Health, wide_field: usize) -> Option<Health> {
    let fine = bits.read(1)? != 0;
    let maximum = if bits.read(1)? != 0 {
        bits.read(14)? as i32
    } else if previous.maximum == 0 {
        200
    } else {
        previous.maximum
    };
    let current = if fine {
        maximum
    } else {
        let current = bits.read(14)? as i32;
        bits.read(2)?;
        current
    };
    let armour = if bits.read(1)? == 0 {
        bits.read(wide_field)? as i32
    } else {
        0
    };
    let use_default = bits.read(1)? != 0;
    let has_override = bits.read(1)? != 0;
    if has_override {
        bits.read(wide_field)?;
    }
    if !use_default {
        bits.read(wide_field)?;
    }
    let damage_source = if bits.read(1)? != 0 {
        bits.read(wide_field)? as u16
    } else {
        0
    };
    let cause_of_death = bits.read(32)? as i32;
    Some(Health {
        current,
        maximum,
        armour,
        cause_of_death,
        damage_source,
        ..Health::default()
    })
}

pub(super) fn vehicle(mut bits: Bits<'_>, previous: Health, wide_field: usize) -> Option<Health> {
    bits.read(2)?;
    let engine_damaged = bits.read(1)? != 0;
    let tank_damaged = bits.read(1)? != 0;
    let engine = if engine_damaged {
        bits.read_signed(19)?
    } else {
        1000
    };
    let petrol_tank = if tank_damaged {
        bits.read_signed(19)?
    } else {
        1000
    };
    let tyres_fine = bits.read(1)? != 0;
    let wheels_fine = bits.read(1)? != 0;
    let mut tyres = previous.tyres;
    if !tyres_fine || !wheels_fine {
        let wheels = bits.read(4)?;
        if !tyres_fine {
            for tyre in tyres.iter_mut().take(wheels) {
                if bits.read(1)? != 0 {
                    bits.read(8)?;
                }
                let burst = bits.read(1)? != 0;
                let on_rim = bits.read(1)? != 0;
                bits.read(2)?;
                *tyre = if on_rim { 2 } else { u8::from(burst) };
            }
        }
        if !wheels_fine {
            for _ in 0..wheels {
                if bits.read(1)? != 0 {
                    bits.read(10)?;
                }
            }
        }
    }
    let current = if bits.read(1)? == 0 {
        bits.read_signed(19)?
    } else {
        1000
    };
    let body = if bits.read(1)? == 0 {
        bits.read_signed(19)?
    } else {
        1000
    };
    let repairs = vehicle_repairs(&mut bits, wide_field).unwrap_or(previous.repairs);
    Some(Health {
        current,
        engine,
        body,
        petrol_tank,
        tyres_fine,
        tyres,
        repairs,
        heli: previous.heli,
        ..Health::default()
    })
}

pub(super) fn heli(mut bits: Bits<'_>, previous: HeliHealth) -> Option<HeliHealth> {
    let main_rotor = bits.read(17)? as i32;
    let rear_rotor = bits.read(17)? as i32;
    let boom_broken = bits.read(1)? != 0;
    let boom_breakable = bits.read(1)? != 0;
    let (body, gas_tank, engine) = if bits.read(1)? != 0 {
        (
            bits.read(17)? as i32,
            bits.read(17)? as i32,
            bits.read(17)? as i32,
        )
    } else {
        (previous.body, previous.gas_tank, previous.engine)
    };
    let damage = |bits: &mut Bits<'_>| Some((bits.read_signed(11)? as f32 / 1023.0) * 100.0);
    Some(HeliHealth {
        body,
        gas_tank,
        engine,
        main_rotor,
        rear_rotor,
        main_damage: damage(&mut bits)?,
        rear_damage: damage(&mut bits)?,
        tail_damage: damage(&mut bits)?,
        boom_broken,
        boom_breakable,
        disable_body_explosion: bits.read(1)? != 0,
    })
}

fn vehicle_repairs(bits: &mut Bits<'_>, wide_field: usize) -> Option<u8> {
    if bits.read(1)? != 0 {
        bits.skip(wide_field + 32)?;
    }
    bits.skip(4)?;
    Some(bits.read(4)? as u8)
}
