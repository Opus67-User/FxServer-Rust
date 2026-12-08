use super::{Bits, EntityFlags};

pub(super) fn update(mut bits: Bits<'_>, flags: &mut EntityFlags, id_width: usize) -> Option<()> {
    let radio = bits.read(7)?;
    let state = bits.read(5)?;
    flags.radio_station = radio as u8;
    flags.engine_running = state & 8 != 0;
    flags.engine_starting = state & 4 != 0;
    flags.handbrake = state & 1 != 0;

    let mut doors = flags.doors;
    bits.read(2)?;
    if bits.read(1)? == 0 {
        let default_headlights = bits.read(1)? != 0;
        if !default_headlights {
            bits.read(8)?;
        }
        doors.siren = bits.read(1)? != 0;
        bits.read(1)?;
        if bits.read(1)? != 0 {
            bits.read(1)?;
        }
        bits.read(1)?;
        if bits.read(1)? != 0 {
            doors.lock = bits.read(5)? as u8;
            bits.read(14)?;
            doors.open = bits.read(7)? as u8;
            for (index, position) in doors.positions.iter_mut().enumerate() {
                if doors.open & (1 << index) != 0 {
                    *position = bits.read(4)? as u8;
                }
            }
            let extra_door_states = bits.read(8)? & 0x7f;
            for _ in 0..extra_door_states.count_ones() {
                bits.read(5)?;
            }
        } else {
            doors.lock = 0;
            doors.open = 0;
        }
        if bits.read(1)? != 0 {
            bits.read(6)?;
        }
        bits.read(6)?;
        if bits.read(1)? != 0 {
            bits.read(10)?;
        }
    } else {
        doors.siren = false;
        doors.lock = 0;
        doors.open = 0;
    }
    flags.doors = doors;

    if bits.read(1)? != 0 {
        bits.read(32)?;
        bits.read(id_width)?;
    }
    let has_group = bits.read(1)? != 0;
    if has_group {
        bits.read(26)?;
    }
    if bits.read(1)? != 0 {
        bits.read(id_width)?;
    }
    let lights = bits.read(2)?;
    flags.lights = [lights & 2 != 0, lights & 1 != 0];
    bits.read(3)?;
    bits.read(6)?;
    bits.read(32)?;
    bits.read(3)?;
    bits.read(1)?;
    flags.owned_by_player = bits.read(1)? != 0;
    bits.read(8)?;
    let has_lock = bits.read(1)? != 0;
    let locked_players = if has_lock || has_group {
        bits.read(32)? as u32
    } else {
        0
    };
    flags.doors.locked_for_all = has_lock && locked_players == u32::MAX;
    Some(())
}
