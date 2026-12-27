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
        bits.skip(if is_emblem { 64 } else { 37 })?;
        for _ in 0..4 {
            if bits.read(1)? != 0 {
                bits.skip(148)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::onesync::replication::BitOutput;

    #[test]
    fn emblems_and_badges_keep_the_neon_colour_aligned() {
        for (emblem, width) in [(None, 0), (Some(false), 37), (Some(true), 64)] {
            for badges in [0, 1, 4] {
                let mut output = BitOutput::default();
                output.write(1, usize::from(emblem.is_some()));
                if let Some(is_texture) = emblem {
                    output.write(1, usize::from(is_texture));
                    output.write(width, 0);
                    for badge in 0..4 {
                        output.write(1, usize::from(badge < badges));
                        if badge < badges {
                            output.write(64, 0);
                            output.write(64, 0);
                            output.write(20, 0);
                        }
                    }
                }
                output.write(1, 1);
                output.write(24, 0x0a141e);
                let mut bits = Bits::new(&output.bytes);
                assert_eq!(neon(&mut bits), Some(Some([10, 20, 30])));
            }
        }
    }
}
