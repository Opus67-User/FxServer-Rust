use super::*;

struct Transfer {
    payload: Vec<u8>,
    packets: Vec<Vec<u8>>,
}

fn transfers(version: Version) -> Vec<Transfer> {
    (1..=3_u64)
        .map(|id| {
            let payload: Vec<_> = (0..640 * 1024 + id as usize * 17)
                .map(|i| (i ^ (i >> 8) ^ id as usize) as u8)
                .collect();
            let mut bytes = match version {
                Version::Legacy => b"\0\x02a\0".to_vec(),
                Version::V2 => b"\x01\0a".to_vec(),
            };
            bytes.extend_from_slice(&payload);
            let chunks = bytes.chunks(version.fragment_size());
            let count = chunks.len();
            let packets = chunks
                .enumerate()
                .map(|(index, chunk)| match version {
                    Version::Legacy => {
                        let mut body = id.to_be_bytes().to_vec();
                        let packed =
                            (index as u64) << 31 | (count as u64) << 14 | (chunk.len() as u64) << 4;
                        body.extend_from_slice(&packed.to_be_bytes()[2..]);
                        for byte in chunk {
                            *body.last_mut().unwrap() |= byte >> 4;
                            body.push(byte << 4);
                        }
                        body
                    }
                    Version::V2 => Header {
                        key: TransferKey { version, id },
                        index,
                        count,
                    }
                    .packet(chunk)
                    .data()[4..]
                        .to_vec(),
                })
                .collect();
            Transfer { payload, packets }
        })
        .collect()
}

fn fill(
    peer: &mut LatentPeer,
    state: &StartupState,
    version: Version,
    events: &[Transfer],
) -> Instant {
    let mut now = Instant::now();
    for event in events {
        for packet in event.packets[1..].iter().rev().chain([&event.packets[1]]) {
            now += Duration::from_millis(10);
            assert!(matches!(
                peer.receive(state, version, packet, now),
                Receive::Data { complete: None, .. }
            ));
        }
    }
    assert_eq!(peer.pending_count, events.len());
    now
}

fn finish(
    peer: &mut LatentPeer,
    state: &StartupState,
    version: Version,
    events: &[Transfer],
    now: Instant,
) {
    for event in events {
        let first = &event.packets[0];
        let Receive::Data {
            complete: Some((name, payload)),
            ..
        } = peer.receive(state, version, first, now)
        else {
            panic!("missing completed transfer")
        };
        assert_eq!(name, b"a");
        assert_eq!(payload, event.payload);
        assert!(matches!(
            peer.receive(state, version, first, now),
            Receive::Data { complete: None, .. }
        ));
    }
    assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
}

#[test]
fn reassembles_interleaved_large_transfers_and_expires_partial_data() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let state = StartupState::read(&settings);
    for version in [Version::Legacy, Version::V2] {
        let events = transfers(version);
        let mut peer = LatentPeer::default();
        let now = fill(&mut peer, &state, version, &events);
        peer.prepare_tick(now + ENTRY_LIFETIME, true);
        assert!(peer.received.is_empty());
        assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
        let mut peer = LatentPeer::default();
        let now = fill(&mut peer, &state, version, &events);
        finish(&mut peer, &state, version, &events, now);
    }
}
