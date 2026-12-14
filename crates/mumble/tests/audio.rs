use fxserver_mumble::protocol::{relay_audio, tunneled_audio};

#[test]
fn positional_audio_keeps_the_session_and_strips_coordinates_in_the_unpositioned_copy() {
    let mut packet = vec![0x80, 1, 2, 0xab, 0xcd];
    packet.extend_from_slice(&[42; 12]);
    let relay = relay_audio(128, &packet).unwrap();
    let plain = [0x83, 0x80, 0x80, 1, 2, 0xab, 0xcd];
    assert_eq!(tunneled_audio(&relay.unpositioned), Some(plain.as_slice()));
    let mut positioned = plain.to_vec();
    positioned.extend_from_slice(&[42; 12]);
    assert_eq!(tunneled_audio(&relay.full), Some(positioned.as_slice()));
}

#[test]
fn malformed_audio_does_not_produce_a_relay_packet() {
    for input in [
        &[0x80, 1, 2, 0xab][..],
        &[0x80, 1, 1, 0xab, 0xcd],
        &[0x80, 0x80],
    ] {
        assert!(relay_audio(1, input).is_none());
    }
}
