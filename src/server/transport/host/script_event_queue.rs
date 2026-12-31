use super::super::*;
use super::MAX_DEFERRED_SCRIPT_EVENTS;
use crate::{
    config::ServerConfig,
    server::{script_events::GameEventRelay, sessions::PlayerSnapshot},
};

fn event(source: &PlayerSnapshot, index: usize) -> IncomingEvent {
    IncomingEvent::Game {
        name: b"weaponDamageEvent",
        arguments: index.to_le_bytes().to_vec(),
        relay: GameEventRelay {
            source: source.clone(),
            targets: Vec::new(),
            hits: Vec::new(),
            takeovers: Vec::new(),
            name: "WEAPON_DAMAGE_EVENT",
            event: Vec::new(),
        },
    }
}

#[tokio::test]
async fn game_events_wait_in_order_when_the_script_queue_is_full() {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sessions = Sessions::new(1);
    let address = SocketAddr::from(([127, 0, 0, 1], 10000));
    let token = sessions.admit(address.ip(), 1, "Test".into()).unwrap();
    let source = sessions
        .connect_session(address, "1", &token, false)
        .unwrap()
        .identity;
    let (incoming, mut scripts) = mpsc::channel(2);
    let mut game = GameHost::new(
        Arc::from([socket]),
        Discovery::new("Test", "", "", "1".into(), 0),
        sessions,
        None,
        Some(GameEvents {
            incoming,
            outgoing: mpsc::channel(1).1,
            state: StartupState::new(&ServerConfig::default()),
        }),
        None,
        None,
    )
    .unwrap();

    let accepted = MAX_DEFERRED_SCRIPT_EVENTS + 2;
    for index in 0..accepted + 3 {
        game.queue_script_event(event(&source, index));
    }
    assert_eq!(
        game.deferred_script_events.len(),
        MAX_DEFERRED_SCRIPT_EVENTS
    );
    assert_eq!(game.script_event_overflow, 3);
    for expected in (0..accepted).chain([accepted + 3]) {
        let Ok(IncomingEvent::Game { arguments, .. }) = scripts.try_recv() else {
            panic!("missing game event {expected}");
        };
        assert_eq!(arguments, expected.to_le_bytes());
        if expected == 0 {
            game.queue_script_event(event(&source, accepted + 3));
        } else {
            game.flush_script_events();
        }
    }
    assert!(scripts.try_recv().is_err());
    assert_eq!(game.script_event_overflow, 0);
}
