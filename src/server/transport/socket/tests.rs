use super::*;
use crate::server::transport::packets::connect_fields;

#[test]
fn rejects_other_initial_commands_and_duplicate_admission_fields() {
    let hash = 0x1234_abcd_u32;
    let mut packet = vec![0; 4 + ENET_CONNECT_LENGTH];
    packet[..2].copy_from_slice(&ENET_INITIAL_HEADER.to_be_bytes());
    packet[4] = ENET_CONNECT_COMMAND;
    let token_start = packet.len() - 4;
    packet[token_start..].copy_from_slice(&hash.to_be_bytes());
    assert_eq!(
        initial_connect_hash(ENET_INITIAL_HEADER, &packet),
        Some(hash)
    );
    assert_eq!(initial_connect_hash(0x0fff, &packet), None);
    packet.push(0);
    assert_eq!(initial_connect_hash(ENET_INITIAL_HEADER, &packet), None);
    assert_eq!(
        connect_fields(b"token=abc&guid=42"),
        Some(("42".into(), "abc".into()))
    );
    assert_eq!(connect_fields(b"token=abc&guid=42&token=def"), None);
}
