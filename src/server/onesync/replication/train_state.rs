use super::{Bits, TrainState};

pub(super) fn decode(mut bits: Bits<'_>, id_width: usize) -> Option<TrainState> {
    let engine = bits.read(id_width)? as u16;
    let backward = bits.read(id_width)? as u16;
    let forward = bits.read(id_width)? as u16;
    bits.skip(32 + 8)?;
    let carriage_index = bits.read(8)? as u8;
    let track_index = bits.read(8)? as u8;
    bits.skip(8)?;
    let cruise_speed = bits.read_signed(8)? as f32 / 127.0 * 30.0;
    let state = bits.read(3)? as u8;
    let is_engine = bits.read(1)? != 0;
    bits.skip(1)?;
    let is_caboose = bits.read(1)? != 0;
    bits.skip(1)?;
    let direction = bits.read(1)? != 0;
    bits.skip(3)?;
    let stop_at_stations = bits.read(1)? != 0;
    bits.skip(2)?;
    Some(TrainState {
        engine,
        backward,
        forward,
        carriage_index,
        track_index,
        cruise_speed,
        state,
        is_engine,
        is_caboose,
        direction,
        stop_at_stations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::onesync::replication::{BitOutput, NodeData};

    #[test]
    fn decodes_train_state_at_both_object_id_widths() {
        for (width, engine, backward, forward) in [(13, 4097, 4098, 4099), (16, 8193, 8194, 8195)] {
            let mut payload = BitOutput::default();
            for (field_width, value) in [
                (width, engine),
                (width, backward),
                (width, forward),
                (32, 1),
                (8, 5),
                (8, 6),
                (8, 7),
                (8, 37),
                (8, 0xaf),
                (3, 3),
                (11, 0b00101000100),
            ] {
                payload.write(field_width, value);
            }
            let mut node = NodeData {
                bits: payload.bytes,
                len: payload.offset,
            };
            let state = decode(node.reader(), width).unwrap();
            assert_eq!(usize::from(state.engine), engine);
            assert_eq!(usize::from(state.backward), backward);
            assert_eq!(usize::from(state.forward), forward);
            assert_eq!(
                (state.carriage_index, state.track_index, state.state),
                (6, 7, 3)
            );
            assert_eq!(state.cruise_speed.to_bits(), 0xc131_a347);
            assert!(!state.is_engine);
            assert!(state.is_caboose && state.direction && state.stop_at_stations);
            node.len -= 1;
            assert!(decode(node.reader(), width).is_none());
        }
    }
}
