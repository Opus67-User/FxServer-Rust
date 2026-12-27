use super::super::{BitOutput, ClientClone, OwnerFrame, Replication};
use ClientClone::{Frame, Timestamp};

fn vehicle(object_id: u16) -> ClientClone {
    let mut bits = BitOutput::default();
    for _ in 0..2 {
        bits.write(13, 5);
        bits.write(5, 25);
    }
    bits.write(24, 0);
    ClientClone::Create {
        object_id,
        entity_type: 0,
        uniqifier: 14,
        creation_token: 0,
        payload: bits.bytes,
    }
}

fn position(sector: usize) -> ClientClone {
    let mut bits = BitOutput::default();
    bits.write(3, 0b101);
    bits.write(1, 1);
    bits.write(13, 26);
    bits.write(10, sector);
    bits.write(10, 512);
    bits.write(6, 25);
    bits.write(1, 1);
    bits.write(13, 36);
    bits.write(24, 0);
    bits.write(12, 4095);
    bits.write(16, 0);
    ClientClone::Sync {
        object_id: 2,
        uniqifier: 14,
        payload: bits.bytes,
    }
}

#[test]
fn mixed_frames_preserving_the_number_alone_accepts_both_timestamp_orders() {
    for unnumbered in [1005, 1015] {
        for preserve in [false, true] {
            let mut sync = Replication::new(super::super::codec::WireFormat::Standard);
            sync.add_peer(1);
            let send = |sync: &mut Replication, now, records| {
                sync.handle_clones(1, records, |_| true, now).unwrap().frame
            };
            send(
                &mut sync,
                1,
                vec![Frame(100), Timestamp(1000), vehicle(2), position(512)],
            );
            let initial = sync.entities[&2].position_3d().unwrap();
            send(&mut sync, 2, vec![Timestamp(unnumbered), position(513)]);
            let current = sync.entities[&2].position_3d().unwrap();
            assert_ne!(current, initial);
            assert_eq!(sync.entities[&2].timestamp, unnumbered);
            assert!(sync.entities[&2].owner_frame.is_none());
            if preserve {
                sync.entities.get_mut(&2).unwrap().owner_frame = Some(OwnerFrame::Received(100));
            }
            send(&mut sync, 3, vec![Frame(102), Timestamp(1020), vehicle(3)]);
            let ack = send(
                &mut sync,
                4,
                vec![Frame(101), Timestamp(1010), position(512)],
            );
            assert_eq!(ack, Some(101));
            assert_eq!(sync.players[&1].client_frame, Some(102));
            assert_eq!(sync.entities[&3].timestamp, 1020);
            let entity = &sync.entities[&2];
            assert_eq!(entity.timestamp, if preserve { 1010 } else { unnumbered });
            assert_eq!(
                entity.position_3d().unwrap(),
                if preserve { initial } else { current }
            );
        }
    }
}
