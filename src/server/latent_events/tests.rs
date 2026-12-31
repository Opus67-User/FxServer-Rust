use super::*;

fn tick(peer: &mut LatentPeer, now: Instant, send: impl FnMut(Packet)) {
    let mut budget = MAX_SEND_PER_TICK;
    if peer.prepare_tick(now, true) {
        peer.send_due(now, Duration::from_millis(20), &mut budget, send);
    }
}

fn v2(id: u64, index: usize, count: usize, data: &[u8]) -> Packet {
    Header {
        key: TransferKey {
            version: Version::V2,
            id,
        },
        index,
        count,
    }
    .packet(data)
}

#[test]
fn decodes_a_legacy_message_and_acknowledges_its_nibble_header() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&settings);
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let packet = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00, 0x00, 0x00, 0x00, 0x40, 0x50, 0x00,
        0x26, 0x10, 0x09, 0x00,
    ];
    let Receive::Data { ack, complete } = peer.receive(&settings, Version::Legacy, &packet, now)
    else {
        panic!("valid legacy event must be acknowledged");
    };
    assert_eq!(complete, Some((b"a".to_vec(), vec![0x90])));
    assert_eq!(
        &ack.data()[4..],
        &[
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0, 0, 0, 0, 0x40, 0
        ]
    );
    assert!(matches!(
        peer.receive(&settings, Version::Legacy, &packet, now),
        Receive::Data { complete: None, .. }
    ));
    assert!(matches!(
        peer.receive(&settings, Version::Legacy, &packet[..18], now),
        Receive::Ignored
    ));
}

#[test]
fn both_versions_share_pending_capacity_until_completion() {
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&state);
    let now = Instant::now();
    let mut peer = LatentPeer::default();
    peer.set_pending_limit(1);
    let first = v2(4, 1, 2, b"z");
    let legacy = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0, 0, 0, 0, 0x40, 0x50, 0, 0x26, 0x10,
        0x09, 0,
    ];
    for _ in 0..2 {
        assert!(matches!(
            peer.receive(&settings, Version::V2, &first.data()[4..], now),
            Receive::Data { complete: None, .. }
        ));
    }
    assert!(matches!(
        peer.receive(&settings, Version::Legacy, &legacy, now),
        Receive::Ignored
    ));
    let mut data = vec![b'x'; 2047];
    data[..3].copy_from_slice(b"\x01\0a");
    let last = v2(4, 0, 2, &data);
    let Receive::Data {
        complete: Some((name, payload)),
        ..
    } = peer.receive(&settings, Version::V2, &last.data()[4..], now)
    else {
        panic!("missing completed transfer")
    };
    assert_eq!(name, b"a");
    assert_eq!(payload.len(), 2045);
    assert_eq!(payload.last(), Some(&b'z'));
    assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
    assert!(matches!(
        peer.receive(&settings, Version::Legacy, &legacy, now),
        Receive::Data {
            complete: Some(_),
            ..
        }
    ));
}

#[test]
fn both_formats_reassemble_the_local_payload_boundary() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&settings);
    for version in [Version::Legacy, Version::V2] {
        for length in [MAX_LATENT_EVENT_PAYLOAD, MAX_LATENT_EVENT_PAYLOAD + 1] {
            let mut peer = LatentPeer::default();
            let mut bytes = match version {
                Version::Legacy => b"\0\x02a\0".to_vec(),
                Version::V2 => b"\x01\0a".to_vec(),
            };
            bytes.resize(bytes.len() + length, 42);
            let size = version.fragment_size();
            let count = bytes.len().div_ceil(size);
            let start = Instant::now();
            let mut delivered = Vec::new();
            for (index, data) in bytes.chunks(size).enumerate() {
                let packet = match version {
                    Version::Legacy => {
                        let mut body = 1_u64.to_be_bytes().to_vec();
                        let header = ((index as u64) << 31)
                            | ((count as u64) << 14)
                            | ((data.len() as u64) << 4);
                        body.extend_from_slice(&header.to_be_bytes()[2..]);
                        for byte in data {
                            *body.last_mut().unwrap() |= byte >> 4;
                            body.push(byte << 4);
                        }
                        body
                    }
                    Version::V2 => v2(1, index, count, data).data()[4..].to_vec(),
                };
                let now = start + Duration::from_millis(index as u64 * 10);
                let Receive::Data { complete, .. } = peer.receive(&settings, version, &packet, now)
                else {
                    panic!("fragment {index} rejected")
                };
                if let Some((name, payload)) = complete {
                    assert_eq!(name, b"a");
                    assert!(payload.iter().all(|&byte| byte == 42));
                    delivered.push((index, payload.len()));
                }
            }
            if length == MAX_LATENT_EVENT_PAYLOAD {
                assert_eq!(delivered, [(count - 1, length)]);
            } else {
                assert!(delivered.is_empty());
            }
            assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
        }
    }
}

#[test]
fn default_and_unlimited_pending_settings_keep_memory_limits() {
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&state);
    let now = Instant::now();
    assert_eq!(settings.latent_pending_limit(), 100);
    for limit in [0, settings.latent_pending_limit(), usize::MAX] {
        let mut peer = LatentPeer::default();
        peer.set_pending_limit(limit);
        for id in 0..101 {
            let packet = v2(id, 1, 2, b"x");
            let result = peer.receive(&settings, Version::V2, &packet.data()[4..], now);
            assert_eq!(
                matches!(result, Receive::Data { .. }),
                (id as usize) < limit
            );
        }
        assert_eq!(peer.pending_count, limit.min(101));
        tick(&mut peer, now + ENTRY_LIFETIME, |_| unreachable!());
        assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
    }
}

#[test]
fn v2_packet_and_invalid_ack_budgets_are_independent() {
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let mut settings = StartupState::write(&state);
    for name in [
        "latentEventFlood",
        "latentEventAckAbuse",
        "latentEventAckAbuseFlood",
    ] {
        settings.set_convar(format!("rateLimiter_{name}_burst").as_bytes(), b"1");
        settings.set_convar(format!("rateLimiter_{name}_rate").as_bytes(), b"1");
    }
    let now = Instant::now();
    let mut peer = LatentPeer::default();
    let data = v2(7, 0, 1, b"\x01\0a\x90");
    let ack = v2(8, 0, 1, &[]);
    let mut receive =
        |packet: &Packet, time| peer.receive(&settings, Version::V2, &packet.data()[4..], time);
    assert!(matches!(receive(&data, now), Receive::Data { .. }));
    for _ in 0..2 {
        assert!(matches!(receive(&ack, now), Receive::Ignored));
    }
    assert!(matches!(
        receive(&ack, now),
        Receive::Overflow("latent event ACK overflow.")
    ));
    assert!(matches!(
        receive(&data, now),
        Receive::Overflow("latent event packet overflow.")
    ));
    assert!(matches!(
        receive(&data, now + Duration::from_secs(1)),
        Receive::Data { complete: None, .. }
    ));
}

#[test]
fn reserves_complete_transfers_and_reclaims_expired_capacity() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&settings);
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let count = MAX_EVENT_BYTES.div_ceil(Version::V2.fragment_size());
    for id in 0..2 {
        let packet = v2(id, count - 1, count, b"a");
        assert!(matches!(
            peer.receive(&settings, Version::V2, &packet.data()[4..], now),
            Receive::Data { complete: None, .. }
        ));
    }
    let another = v2(2, 0, 1, b"\x01\0a\x90");
    assert!(matches!(
        peer.receive(&settings, Version::V2, &another.data()[4..], now),
        Receive::Ignored
    ));
    let expired = now + ENTRY_LIFETIME;
    tick(&mut peer, expired, |_| {
        panic!("there are no outbound transfers")
    });
    assert_eq!(peer.pending_bytes, 0);
    assert!(matches!(
        peer.receive(&settings, Version::V2, &another.data()[4..], expired),
        Receive::Data {
            complete: Some(_),
            ..
        }
    ));
}

#[test]
fn disabled_reassembly_expires_both_formats_and_unsent_data_without_transmitting() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&settings);
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let legacy = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x80, 0, 0x80, 0x10, 0];
    let second = v2(1, 1, 2, b"x");
    for (version, packet) in [
        (Version::Legacy, legacy.as_slice()),
        (Version::V2, &second.data()[4..]),
    ] {
        assert!(matches!(
            peer.receive(&settings, version, packet, now),
            Receive::Data { complete: None, .. }
        ));
    }
    let complete = v2(2, 0, 1, b"\x01\0a\x90");
    assert!(matches!(
        peer.receive(&settings, Version::V2, &complete.data()[4..], now),
        Receive::Data {
            complete: Some(_),
            ..
        }
    ));
    let _ = peer.enqueue(1, outgoing_payload(b"test", &[0x90]), 0, now);
    assert!(!peer.prepare_tick(now + ENTRY_LIFETIME - CLEANUP_INTERVAL, false));
    assert_eq!(peer.pending_count, 2);
    assert_eq!(peer.received.len(), 3);
    assert_eq!(peer.sending.len(), 1);
    assert!(!peer.prepare_tick(now + ENTRY_LIFETIME, false));
    assert_eq!((peer.pending_count, peer.pending_bytes), (0, 0));
    assert!(peer.received.is_empty() && peer.sending.is_empty());
    assert!(!peer.prepare_tick(now + ENTRY_LIFETIME, true));
}

#[test]
fn v2_pacing_caps_bursts_and_waits_after_the_last_fragment() {
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let size = Version::V2.fragment_size();
    let bytes = vec![3; size * 84];
    let _ = peer.enqueue(1, bytes.into(), 10_000_000, now);
    let mut sent = Vec::new();
    let mut previous = 0;
    for (elapsed, expected) in [(20, 19), (120, 83), (140, 84), (390, 84), (392, 85)] {
        let mut budget = MAX_SEND_PER_TICK;
        peer.send_due(
            now + Duration::from_millis(elapsed),
            Duration::from_millis(elapsed - previous),
            &mut budget,
            |packet| {
                let (header, data) = Header::read(Version::V2, &packet.data()[4..]).unwrap();
                assert_eq!(header.index, sent.len() % 84);
                sent.push(data.len());
            },
        );
        previous = elapsed;
        assert_eq!(sent.len(), expected);
    }
    assert_eq!(sent[..84].iter().sum::<usize>(), size * 84);
}

#[test]
fn v2_transfers_share_the_tick_budget_and_resume_with_the_next_event() {
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    for id in 1..=2 {
        let _ = peer.enqueue(id, vec![1; 16_384].into(), 10_000_000, now);
    }
    for (elapsed, expected) in [(20, 1), (40, 2)] {
        let mut budget = 2;
        let mut ids = Vec::new();
        peer.send_due(
            now + Duration::from_millis(elapsed),
            Duration::from_millis(20),
            &mut budget,
            |packet| {
                ids.push(
                    Header::read(Version::V2, &packet.data()[4..])
                        .unwrap()
                        .0
                        .key
                        .id,
                );
            },
        );
        assert_eq!(budget, 0);
        assert_eq!(ids, [expected; 2]);
    }
}

#[test]
fn sends_at_the_requested_rate_and_retries_only_the_unacknowledged_fragment() {
    let settings = StartupState::new(&crate::config::ServerConfig::default());
    let settings = StartupState::read(&settings);
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let payload = vec![b'x'; 3000];
    let _ = peer.enqueue(9, outgoing_payload(b"test", &payload), 2047, now);
    let mut packets = Vec::new();
    tick(&mut peer, now, |packet| packets.push(packet));
    assert_eq!(packets.len(), 1);
    let (header, data) = Header::read(Version::V2, &packets[0].data()[4..]).unwrap();
    assert_eq!((header.key.id, header.index, header.count), (9, 0, 2));
    assert_eq!(&data[..6], b"\x04\0test");

    let unsent_ack = v2(9, 1, 2, &[]);
    peer.receive(&settings, Version::V2, &unsent_ack.data()[4..], now);
    let first_ack = v2(9, 0, 2, &[]);
    peer.receive(&settings, Version::V2, &first_ack.data()[4..], now);
    tick(&mut peer, now + Duration::from_millis(1000), |_| {
        panic!("second fragment was sent too soon")
    });
    tick(&mut peer, now + Duration::from_millis(1001), |packet| {
        packets.push(packet)
    });
    assert_eq!(packets.len(), 2);
    let (header, data) = Header::read(Version::V2, &packets[1].data()[4..]).unwrap();
    assert_eq!((header.index, data.len()), (1, 959));
    tick(&mut peer, now + Duration::from_millis(2002), |packet| {
        packets.push(packet)
    });
    assert_eq!(packets.len(), 3);
    assert_eq!(packets[1].data(), packets[2].data());
    peer.receive(
        &settings,
        Version::V2,
        &unsent_ack.data()[4..],
        now + Duration::from_millis(2002),
    );
    tick(&mut peer, now + Duration::from_secs(3), |_| {
        panic!("transfer is complete")
    });
    assert!(peer.sending.is_empty());
}

#[test]
fn v2_drains_seventeen_transfers_in_two_rounds() {
    let mut peer = LatentPeer::default();
    let start = Instant::now();
    let size = Version::V2.fragment_size();
    for id in 1..=17 {
        let _ = peer.enqueue(
            id,
            outgoing_payload(b"x", &vec![id as u8; size]),
            10_000_000,
            start,
        );
    }
    let mut seen = Vec::new();
    for step in 1..=34 {
        let now = start + Duration::from_millis(step * 5);
        if !peer.prepare_tick(now, true) {
            break;
        }
        let mut budget = 1;
        let mut sent = None;
        peer.send_due(now, Duration::from_millis(5), &mut budget, |packet| {
            let (h, data) = Header::read(Version::V2, &packet.data()[4..]).unwrap();
            assert_eq!(h.count, 2);
            assert_eq!(data.last(), Some(&(h.key.id as u8)));
            seen.push((h.index, h.key.id));
            sent = Some(h);
        });
        assert_eq!(budget, 0);
        assert_eq!(peer.acknowledge(sent.unwrap(), now), Reason::Accepted);
    }
    assert!(!peer.prepare_tick(start + Duration::from_millis(175), true));
    assert_eq!(peer.sending_bytes, 0);
    let expected = (0..2).flat_map(|i| (1..=17).map(move |id| (i, id)));
    assert_eq!(seen, expected.collect::<Vec<_>>());
}

#[test]
fn v2_sends_events_beyond_one_tick_later_and_loses_none() {
    const EVENTS: usize = 3 * MAX_SEND_PER_TICK + 7;
    let mut peer = LatentPeer::default();
    let start = Instant::now();
    for id in 0..EVENTS {
        assert!(
            peer.enqueue(id as u64, outgoing_payload(b"test", &[1]), 0, start)
                .is_ok()
        );
    }
    let mut arrived = std::collections::HashSet::new();
    for step in 1..=4 {
        let now = start + Duration::from_millis(step * 20);
        let mut packets = Vec::new();
        tick(&mut peer, now, |packet| packets.push(packet));
        assert!(packets.len() <= MAX_SEND_PER_TICK);
        for packet in packets {
            let (header, _) = Header::read(Version::V2, &packet.data()[4..]).unwrap();
            assert!(arrived.insert(header.key.id));
            assert_eq!(peer.acknowledge(header, now), Reason::Accepted);
        }
    }
    assert_eq!(arrived.len(), EVENTS);
    assert!(!peer.prepare_tick(start + Duration::from_millis(100), true));
}

#[test]
fn a_full_queue_reports_its_first_dropped_event() {
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let event = outgoing_payload(b"test", &[1]);
    let mut add = |id: usize| peer.enqueue(id as u64, event.clone(), 0, now).is_ok();
    assert!((0..MAX_SENDING).all(&mut add));
    assert!(!add(MAX_SENDING));
    assert!(add(MAX_SENDING + 1));
    assert_eq!(peer.sending.len(), MAX_SENDING);
}

#[test]
fn v2_keeps_the_pending_byte_limit() {
    let mut peer = LatentPeer::default();
    let now = Instant::now();
    let large = outgoing_payload(&[b'x'; MAX_EVENT_NAME], &vec![1; MAX_SENT_EVENT_PAYLOAD]);
    let _ = peer.enqueue(1, large.clone(), 0, now);
    let _ = peer.enqueue(2, large, 0, now);
    let _ = peer.enqueue(3, outgoing_payload(b"x", &[1]), 0, now);
    assert_eq!(peer.sending.len(), 2);
    assert!(!peer.prepare_tick(now + ENTRY_LIFETIME, true));
    assert_eq!(peer.sending_bytes, 0);
    let _ = peer.enqueue(4, outgoing_payload(b"x", &[1]), 0, now + ENTRY_LIFETIME);
    assert_eq!(peer.sending.len(), 1);
}
