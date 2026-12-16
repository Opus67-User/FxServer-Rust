use super::super::*;
use super::outgoing_payload;

impl GameHost {
    fn scan_latent_event(&mut self, target: Option<u16>, name: &[u8], payload: &[u8], bps: i32) {
        if !self.latent_events_enabled() {
            return;
        }
        let id = self.next_latent_event;
        self.next_latent_event = id.wrapping_add(1);
        let bytes = outgoing_payload(name, payload);
        let now = Instant::now();
        for state in self.peers.values_mut() {
            if state
                .player
                .as_ref()
                .is_some_and(|player| target.is_none_or(|target| target == player.id))
            {
                state.latent.enqueue(id, Arc::clone(&bytes), bps, now);
            }
        }
    }
}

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
            last_pistol_impact: None,
            script_budget: EventBudget::default(),
            latent_script_budget: EventBudget::default(),
            latent: LatentPeer::default(),
            managed_blips: false,
            game_event_budget: GameEventBudget::default(),
            sent_bags: SentBags::default(),
            state_bag_budget: state_bag_ingress::PeerBudget::default(),
            routes: RouteStats::default(),
            command_budget: CommandBudget::new(),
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
#[ignore = "release profiling"]
async fn profile_latent_routing() {
    let count: u16 = std::env::var("LATENT_PEERS").unwrap().parse().unwrap();
    assert!([100, 500, 1000].contains(&count));
    let mut game = fixture(count).await;
    let queue = if std::env::var_os("LATENT_SCAN").is_some() {
        GameHost::scan_latent_event
    } else {
        GameHost::queue_latent_event
    };
    let mut elapsed = Duration::ZERO;
    for _ in 0..10 {
        let start = Instant::now();
        for index in 0..50000 {
            queue(&mut game, Some(index % count + 1), b"test", &[1; 64], 25000);
        }
        elapsed += start.elapsed();
        let now = Instant::now();
        for peer in 0..count {
            assert_eq!(
                due(&mut game, usize::from(peer), now),
                usize::from(50000 / count)
            );
            game.peers
                .get_mut(&PeerID(usize::from(peer)))
                .unwrap()
                .latent = LatentPeer::default();
        }
    }
    eprintln!("{count} peers, 500000 targeted events: {elapsed:?}");
}
