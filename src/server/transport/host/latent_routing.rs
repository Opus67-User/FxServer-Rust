use super::super::*;
use crate::config::ServerConfig;

async fn fixture(count: u16) -> GameHost {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut game = GameHost::new(
        Arc::from([socket]),
        Discovery::new("Test", "", "", count.to_string(), 0),
        Sessions::new(count),
        None,
        Some(GameEvents {
            incoming: mpsc::channel(1).0,
            outgoing: mpsc::channel(1).1,
            state: StartupState::new(&ServerConfig::default()),
        }),
        None,
        None,
    )
    .unwrap();
    for index in 0..count {
        join(&mut game, index);
    }
    game
}

fn join(game: &mut GameHost, index: u16) -> u16 {
    let peer = PeerID(usize::from(index));
    let address = SocketAddr::from(([127, 0, 0, 1], 10000 + index));
    let guid = u64::from(index) + 1;
    let token = game
        .sessions
        .admit(address.ip(), guid, guid.to_string())
        .unwrap();
    let connected = game
        .sessions
        .connect_session(address, &guid.to_string(), &token, false)
        .unwrap();
    let id = connected.identity.net_id();
    game.player_peers.insert(id, peer);
    game.peers.insert(
        peer,
        GamePeer {
            address,
            endpoint: 0,
            token_hash: 0,
            player: Some(Player {
                id,
                identity: connected.identity,
                name: connected.name,
                slot: None,
            }),
            waiting: None,
            last_packet: Instant::now(),
            last_frame: Instant::now(),
            strict_lockdown: false,
            script_budget: EventBudget::default(),
            latent_script_budget: EventBudget::default(),
            latent: LatentPeer::default(),
            managed_blips: false,
            game_event_budget: Bucket::default(),
            sent_bags: SentBags::default(),
            state_bag_budget: state_bag_ingress::PeerBudget::default(),
            routes: RouteStats::default(),
            routed: false,
            command_budget: EventBudget::default(),
        },
    );
    id
}

fn due(game: &mut GameHost, peer: usize, now: Instant) -> usize {
    let mut budget = 1024;
    game.peers.get_mut(&PeerID(peer)).unwrap().latent.send_due(
        now,
        Duration::ZERO,
        &mut budget,
        |_| {},
    );
    1024 - budget
}

#[tokio::test]
async fn targets_paces_and_reuses_disconnected_id() {
    let mut game = fixture(3).await;
    game.queue_latent_event(Some(2), b"event", &[0; 3000], 20470);
    let now = Instant::now();
    assert_eq!(due(&mut game, 0, now), 0);
    assert_eq!(due(&mut game, 1, now), 1);
    assert_eq!(due(&mut game, 2, now), 0);
    assert_eq!(due(&mut game, 1, now + Duration::from_millis(100)), 0);
    assert_eq!(due(&mut game, 1, now + Duration::from_millis(101)), 1);

    let events = game.script_events.take();
    game.remove(PeerID(1), "test", "test", 3);
    game.script_events = events;
    assert!(!game.player_peers.contains_key(&2));
    game.queue_latent_event(Some(2), b"missing", b"", 0);
    assert_eq!(join(&mut game, 3), 2);
    assert_eq!(due(&mut game, 3, Instant::now()), 0);
    game.queue_latent_event(Some(2), b"new", b"", 0);
    game.peers.get_mut(&PeerID(2)).unwrap().player = None;
    game.queue_latent_event(None, b"all", b"", 0);
    let now = Instant::now();
    assert_eq!(due(&mut game, 0, now), 1);
    assert_eq!(due(&mut game, 2, now), 0);
    assert_eq!(due(&mut game, 3, now), 2);
}

#[tokio::test]
async fn player_dropped_keeps_its_place_between_queued_player_events() {
    let mut game = fixture(2).await;
    let (incoming, mut scripts) = mpsc::channel(1);
    game.script_events.as_mut().unwrap().incoming = incoming;
    let body = b"\x06\x00event\0\x90";
    game.receive_server_event(PeerID(0), 1, body);
    game.receive_server_event(PeerID(0), 1, body);
    game.remove(PeerID(0), "bye", "test", 2);
    game.receive_server_event(PeerID(1), 2, body);

    for _ in 0..2 {
        assert!(
            matches!(scripts.try_recv(), Ok(IncomingEvent::Resource(event)) if event.source == 1)
        );
        game.flush_script_events();
    }
    assert!(
        matches!(scripts.try_recv(), Ok(IncomingEvent::PlayerDropped(notice)) if notice.source() == Some(1))
    );
    assert_eq!(join(&mut game, 0), 1);
    game.flush_script_events();
    assert!(matches!(scripts.try_recv(), Ok(IncomingEvent::Resource(event)) if event.source == 2));
}

#[tokio::test]
async fn events_from_two_players_wait_in_order_for_a_busy_script_thread() {
    let mut game = fixture(2).await;
    let (incoming, mut scripts) = mpsc::channel(16);
    game.script_events.as_mut().unwrap().incoming = incoming;
    for index in 0..200_u8 {
        let mut body = 6_u16.to_le_bytes().to_vec();
        body.extend_from_slice(b"event\0");
        body.extend([0x91, 0xcc, index]);
        for (peer, source) in [(0, 1), (1, 2)] {
            game.receive_server_event(PeerID(peer), source, &body);
        }
    }
    let mut delivered = [Vec::new(), Vec::new()];
    while let Ok(IncomingEvent::Resource(event)) = scripts.try_recv() {
        delivered[usize::from(event.source) - 1].push(event.payload[2]);
        game.flush_script_events();
    }
    let expected: Vec<_> = (0..200).collect();
    assert_eq!(delivered, [expected.clone(), expected]);
}
