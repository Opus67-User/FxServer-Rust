use super::{Bits, VehicleAppearance};

pub(super) fn vehicle(mut bits: Bits<'_>) -> Option<VehicleAppearance> {
    let paint = pair(&mut bits)?;
    let extras = pair(&mut bits)?;
    let interior = bits.read(8)? as u8;
    let dashboard = bits.read(8)? as u8;
    let primary_rgb = optional_rgb(&mut bits)?;
    let secondary_rgb = optional_rgb(&mut bits)?;
    bits.read(8)?;

    let (dirt, disabled_extras, livery, roof_livery) = if bits.read(1)? != 0 {
        let dirt = bits.read(5)? as u8;
        let disabled_extras = bits.read(16)? as u16;
        let livery = if bits.read(1)? != 0 {
            bits.read(5)? as i8
        } else {
            0
        };
        let roof = if bits.read(1)? != 0 {
            bits.read(5)? as i8
        } else {
            0
        };
        (dirt, disabled_extras, livery, roof)
    } else {
        (1, 0, -1, -1)
    };

    let wheel = if bits.read(2)? != 0 {
        for _ in 0..13 {
            if bits.read(1)? != 0 {
                bits.read(32)?;
            }
        }
        if bits.read(1)? != 0 {
            bits.read(6)?;
        }
        bits.read(8)?;
        let wheel = bits.read(4)? as u8;
        if bits.read(1)? != 0 {
            bits.read(8)?;
        }
        bits.read(2)?;
        wheel
    } else {
        255
    };

    let tint = if bits.read(1)? != 0 {
        bits.read(8)? as u8
    } else {
        0
    };
    let smoke = optional_rgb(&mut bits)?.unwrap_or([255; 3]);
    let mut plate = [b' '; 8];
    if bits.read(1)? != 0 {
        for character in &mut plate {
            *character = bits.read(7)? as u8;
        }
    }

    let plate_index = bits.read(32)? as i32;
    let horn = bits.read(32)? as i32;
    Some(VehicleAppearance {
        paint,
        extras,
        disabled_extras,
        interior,
        dashboard,
        primary_rgb,
        secondary_rgb,
        dirt,
        livery,
        roof_livery,
        wheel,
        tint,
        smoke,
        plate,
        plate_index,
        horn,
        neon: neon(&mut bits).flatten(),
    })
}

fn neon(bits: &mut Bits<'_>) -> Option<Option<[u8; 3]>> {
    if bits.read(1)? != 0 {
        let is_emblem = bits.read(1)? != 0;
        bits.skip(if is_emblem { 32 } else { 37 })?;
        for _ in 0..4 {
            if bits.read(1)? != 0 {
                bits.skip(152)?;
            }
        }
    }
    optional_rgb(bits)
}

fn pair(bits: &mut Bits<'_>) -> Option<[u8; 2]> {
    Some([bits.read(8)? as u8, bits.read(8)? as u8])
}

fn optional_rgb(bits: &mut Bits<'_>) -> Option<Option<[u8; 3]>> {
    if bits.read(1)? == 0 {
        return Some(None);
    }
    let [red, green] = pair(bits)?;
    Some(Some([red, green, bits.read(8)? as u8]))
}
