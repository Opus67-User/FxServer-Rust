use super::Bits;
use crate::server::onesync::world::{AircraftControls, AircraftLockOn};

pub(super) fn helicopter_controls(
    mut bits: Bits<'_>,
    previous: AircraftControls,
) -> Option<AircraftControls> {
    let yaw = bits.read_signed(8)? as f32 * (1.0 / 127.0);
    let pitch = bits.read_signed(8)? as f32 * (1.0 / 127.0);
    let roll = bits.read_signed(8)? as f32 * (1.0 / 127.0);
    let throttle = bits.read(8)? as f32 * (2.0 / 255.0);
    let engine_off = bits.read(1)? != 0;
    let landing_gear = if bits.read(1)? != 0 {
        bits.read(3)? as u8
    } else {
        0
    };
    let (side_rcs_throttle, thruster_throttle) = if bits.read(1)? != 0 {
        (
            bits.read_signed(9)? as f32 * (1.0 / 255.0),
            bits.read_signed(9)? as f32 * (1.0 / 255.0),
        )
    } else {
        (previous.side_rcs_throttle, previous.thruster_throttle)
    };
    Some(AircraftControls {
        pitch,
        roll,
        throttle,
        yaw,
        engine_off,
        landing_gear,
        side_rcs_throttle,
        thruster_throttle,
        ..previous
    })
}

pub(super) fn plane_flight_nozzle(mut bits: Bits<'_>) -> Option<f32> {
    bits.skip(33)?;
    if bits.read(1)? != 0 {
        bits.skip(8)?;
    }
    if bits.read(1)? != 0 {
        Some(bits.read(8)? as f32 * (1.0 / 255.0))
    } else {
        Some(0.0)
    }
}

pub(super) fn plane_lock_on(mut bits: Bits<'_>, id_width: usize) -> Option<AircraftLockOn> {
    bits.skip(3)?;
    let damaged_sections = bits.read(1)? != 0;
    let broken_sections = bits.read(1)? != 0;
    let broken_rotors = bits.read(1)? != 0;
    let enabled_rotors = bits.read(1)? != 0;
    bits.skip(7)?;
    for _ in 0..2 {
        if bits.read(1)? != 0 {
            bits.skip(13 * 7)?;
        }
    }
    if damaged_sections {
        let sections = bits.read(id_width)? & 0x1fff;
        bits.skip(sections.count_ones() as usize * 6)?;
    }
    bits.skip(usize::from(broken_sections) * id_width)?;
    bits.skip(usize::from(broken_rotors) * 8)?;
    bits.skip(usize::from(enabled_rotors) * 8)?;
    let locked = bits.read(1)? != 0;
    bits.skip(2)?;

    if !locked {
        return Some(AircraftLockOn::default());
    }
    Some(AircraftLockOn {
        target: bits.read(id_width)? as u16,
        state: bits.read(2)? as u8,
    })
}
