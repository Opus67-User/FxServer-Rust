use super::*;
use crate::server::sessions::Sessions;

#[test]
#[ignore = "characterizes Rust behavior pending a stock 38781 comparison"]
fn invalid_channel_with_self_mute() {
    let voice = Voice::default();
    let sessions = Sessions::new(2).with_voice(Some(voice.clone()));
    let connect = |guid: u64, name: &str| {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let peer = socket.local_addr().unwrap();
        let token = sessions.admit(peer.ip(), guid, name.into()).unwrap();
        let (id, _) = sessions.connect(peer, &guid.to_string(), &token).unwrap();
        let identity = sessions.connected_snapshot(id).unwrap();
        let connection = voice
            .connect(identity, format!("[{id}] {name}"), peer.ip())
            .unwrap();
        (socket, connection)
    };
    let (_first_socket, sender) = connect(101, "First");
    let (_second_socket, mut peer) = connect(102, "Second");
    let audio = |sequence| sender.lease.audio(&[0x80, sequence, 3, 0xf8, 0xff, 0xfe]);
    let expect_audio = |peer: &mut Connection, sequence| {
        let packet = peer.outgoing.try_recv().unwrap();
        assert_eq!(&packet[..2], &AUDIO.to_be_bytes());
        assert_eq!(packet[8], sequence);
    };
    audio(1);
    expect_audio(&mut peer, 1);
    sender.lease.update(UserState {
        channel_id: Some(999),
        self_mute: Some(true),
        ..Default::default()
    });
    assert!(peer.outgoing.is_empty());
    audio(2);
    assert!(peer.outgoing.is_empty());
    sender.lease.update(UserState {
        self_mute: Some(false),
        ..Default::default()
    });
    let packet = peer.outgoing.try_recv().unwrap();
    assert_eq!(&packet[..2], &USER_STATE.to_be_bytes());
    let update = UserState::decode(&packet[6..]).unwrap();
    assert_eq!(update.session, Some(sender.lease.session));
    assert_eq!(update.self_mute, Some(false));
    audio(3);
    expect_audio(&mut peer, 3);
}
