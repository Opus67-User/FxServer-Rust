use super::Bits;
use crate::server::onesync::world::AircraftControls;

pub(super) fn helicopter_controls(mut bits: Bits<'_>) -> Option<AircraftControls> {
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
    Some(AircraftControls {
        pitch,
        roll,
        throttle,
        yaw,
        engine_off,
        landing_gear,
    })
}
