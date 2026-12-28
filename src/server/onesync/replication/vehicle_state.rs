use super::{Bits, EntityFlags};
use crate::server::onesync::world::{BoatCondition, VehicleDamage};

pub(super) fn boat_condition(mut bits: Bits<'_>) -> Option<BoatCondition> {
    let anchored = bits.read(1)? != 0;
    let wrecked_action = bits.read(2)? as u8;
    bits.skip(3)?;
    let sink_timer_active = bits.read_signed(14)? != 0;
    let movement_resistant = bits.read(1)? != 0;
    if movement_resistant && bits.read(1)? == 0 {
        bits.skip(16)?;
    }
    Some(BoatCondition {
        anchored,
        wrecked_action,
        sink_timer_or_resistance_active: sink_timer_active || movement_resistant,
    })
}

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
    if bits.read(1)? != 0 {
        bits.read(2 * id_width)?;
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
    let locked_players = if has_lock { bits.read(32)? as u32 } else { 0 };
    flags.doors.locked_for_all = has_lock && locked_players == u32::MAX;
    Some(())
}

pub(super) fn damage(mut bits: Bits<'_>) -> Option<VehicleDamage> {
    if bits.read(1)? != 0 {
        bits.skip(12)?;
    }
    let damaged_by_bullets = bits.read(1)? != 0;
    if damaged_by_bullets {
        bits.skip(48)?;
    }
    if bits.read(1)? != 0 {
        bits.skip(4)?;
    }
    if bits.read(1)? != 0 {
        bits.skip(22)?;
    }
    let broken_windows = if bits.read(1)? != 0 {
        (bits.read(8)? as u8).reverse_bits()
    } else {
        0
    };
    Some(VehicleDamage {
        damaged_by_bullets,
        broken_windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::onesync::replication::{BitOutput, NodeData};

    #[test]
    fn decodes_boat_flags_with_timer_and_optional_resistance() {
        for (timer, movement_resistant, active) in [
            (0, false, false),
            (0x2000, false, false),
            (13, false, true),
            (0x200d, false, true),
            (0, true, true),
        ] {
            let mut payload = BitOutput::default();
            for (width, field) in [(1, 1), (2, 2), (3, 7), (14, timer)] {
                payload.write(width, field);
            }
            payload.write(1, usize::from(movement_resistant));
            if movement_resistant {
                payload.write(1, 0);
                payload.write(16, 123);
            }
            let mut node = NodeData {
                bits: payload.bytes,
                len: payload.offset,
            };
            let condition = boat_condition(node.reader()).unwrap();
            assert!(condition.anchored);
            assert_eq!(condition.wrecked_action, 2);
            assert_eq!(condition.sink_timer_or_resistance_active, active);
            node.len -= 1;
            assert!(boat_condition(node.reader()).is_none());
        }
    }

    #[test]
    fn attached_vehicle_ids_keep_lights_and_locks_aligned() {
        for id_width in [13, 16] {
            for (linked, locked) in [(false, true), (true, true), (true, false)] {
                let mut output = BitOutput::default();
                output.write(7 + 5 + 2, 0);
                output.write(1, 1);
                output.write(1, 0);
                output.write(1, usize::from(linked));
                if linked {
                    output.write(2 * id_width, 0);
                }
                output.write(1, 0);
                output.write(2, 0b10);
                output.write(3 + 6, 0);
                output.write(32, 0);
                output.write(3 + 1, 0);
                output.write(1, 1);
                output.write(8, 0);
                output.write(1, usize::from(locked));
                if locked {
                    output.write(32, u32::MAX as usize);
                }
                let node = NodeData {
                    bits: output.bytes,
                    len: output.offset,
                };
                let mut flags = EntityFlags::default();
                update(node.reader(), &mut flags, id_width).unwrap();
                assert_eq!(flags.lights, [true, false]);
                assert!(flags.owned_by_player);
                assert_eq!(flags.doors.locked_for_all, locked);
            }
        }
    }

    #[test]
    fn reads_window_indices_in_wire_order() {
        let damage = damage(Bits::new(&[0x0c, 0x88])).unwrap();
        assert_eq!(damage.broken_windows, 0b1000_1001);
        assert!(!damage.damaged_by_bullets);
    }

    #[test]
    fn separates_clear_damage_from_truncation() {
        let clear = damage(Bits::new(&[0])).unwrap();
        assert_eq!(clear.broken_windows, 0);
        assert!(!clear.damaged_by_bullets);
        assert!(damage(Bits::new(&[0x08])).is_none());
        assert!(damage(Bits::new(&[0x40])).is_none());
    }
}
