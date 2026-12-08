use super::Bits;
use crate::server::onesync::world::AircraftControls;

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
