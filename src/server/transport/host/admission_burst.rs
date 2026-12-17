use super::super::*;
use super::{control, token_hash};
use std::net::Ipv4Addr;

async fn fixture(size: usize) -> GameHost {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    host_with_socket(socket, size)
}

fn host_with_socket(socket: UdpSocket, size: usize) -> GameHost {
    GameHost::new(
        Arc::from([socket]),
        Discovery::new("Test", "", "", size.to_string(), 0),
        Sessions::new(size as u16),
        None,
        None,
        None,
        None,
    )
    .unwrap()
}

fn prepare(game: &mut GameHost, index: usize) -> String {
    let guid = index as u64 + 1;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 10000 + index as u16));
    let token = game
        .sessions
        .admit(address.ip(), guid, guid.to_string())
        .unwrap();
    game.peers.insert(
        PeerID(index),
        GamePeer {
            address,
            endpoint: 0,
            token_hash: token_hash(&token),
            player: None,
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
    format!("token={token}&guid={guid}")
}

#[tokio::test]
async fn cancelled_waiters_rejoin_at_tail() {
    let mut game = fixture(4).await;
    for index in 0..4 {
        let body = prepare(&mut game, index);
        game.queue_connect(PeerID(index), body.as_bytes());
    }
    game.reject(PeerID(2), "Rejected");
    game.peers
        .get_mut(&PeerID(1))
        .unwrap()
        .waiting
        .as_mut()
        .unwrap()
        .started -= Duration::from_secs(91);
    game.update_peers(None);
    assert_eq!(game.waiting_order, [PeerID(0), PeerID(3)]);
    for index in [2, 1] {
        let body = prepare(&mut game, index);
        game.queue_connect(PeerID(index), body.as_bytes());
    }
    assert_eq!(
        game.waiting_order,
        [PeerID(0), PeerID(3), PeerID(2), PeerID(1)]
    );
}

#[tokio::test]
#[ignore = "release admission scaling measurement"]
async fn measure_admission_burst() {
    for size in [64, 128, 256, 512, 1024] {
        let mut game = fixture(size).await;
        for trial in 0..5 {
            let bodies: Vec<_> = (0..size).map(|i| prepare(&mut game, i)).collect();
            let start = Instant::now();
            for (index, body) in bodies.iter().enumerate() {
                game.queue_connect(PeerID(index), body.as_bytes());
            }
            let enqueue = start.elapsed();
            let (scan, retain, addresses, tokens, scans) = measure_queue_scans(&mut game);
            let (indexed, positioned) = measure_queue_alternative(&game);
            assert!(game.waiting_order.iter().copied().eq((0..size).map(PeerID)));
            let start = Instant::now();
            for index in (0..size).step_by(2) {
                game.remove(PeerID(index), "Cancelled", "test", 3);
            }
            let cancel = start.elapsed();
            assert!(
                game.waiting_order
                    .iter()
                    .copied()
                    .eq((1..size).step_by(2).map(PeerID))
            );
            for index in (1..size).step_by(2) {
                game.remove(PeerID(index), "Cancelled", "test", 3);
            }
            assert!(game.waiting_order.is_empty());
            eprintln!(
                "{size} trial={trial} addresses={addresses} tokens={tokens} scans={scans} enqueue={enqueue:?} cancel={cancel:?} scan={scan:?} retain={retain:?} indexed={indexed:?} positioned={positioned:?}"
            );
        }
    }
}

fn measure_queue_alternative(game: &GameHost) -> (Duration, Duration) {
    use std::collections::HashSet;
    let start = Instant::now();
    let mut addresses = HashSet::new();
    let mut tokens = HashSet::new();
    let mut order = VecDeque::new();
    for &peer in &game.waiting_order {
        let state = &game.peers[&peer];
        assert!(addresses.insert(state.address));
        assert!(tokens.insert(state.waiting.as_ref().unwrap().token.clone()));
        order.push_back(peer);
    }
    let indexed = start.elapsed();
    let start = Instant::now();
    for &peer in game.waiting_order.iter().step_by(2) {
        let state = &game.peers[&peer];
        assert!(addresses.remove(&state.address));
        assert!(tokens.remove(&state.waiting.as_ref().unwrap().token));
        let position = order.iter().position(|id| *id == peer).unwrap();
        assert_eq!(order.remove(position), Some(peer));
    }
    let positioned = start.elapsed();
    assert!(
        order
            .iter()
            .eq(game.waiting_order.iter().skip(1).step_by(2))
    );
    for &peer in &order {
        let state = &game.peers[&peer];
        assert!(addresses.remove(&state.address));
        assert!(tokens.remove(&state.waiting.as_ref().unwrap().token));
    }
    assert!(addresses.is_empty() && tokens.is_empty());
    (indexed, positioned)
}

fn measure_queue_scans(game: &mut GameHost) -> (Duration, Duration, usize, usize, usize) {
    let waiting: Vec<_> = game
        .waiting_order
        .iter()
        .map(|peer| game.peers.get_mut(peer).unwrap().waiting.take().unwrap())
        .collect();
    let mut addresses = 0;
    let mut tokens = 0;
    let mut scans = 0;
    let start = Instant::now();
    let mut order = VecDeque::new();
    for (&peer, connection) in game.waiting_order.iter().zip(waiting) {
        let address = game.peers[&peer].address;
        assert!(!game.peers.values().any(|other| {
            addresses += 1;
            (other.address == address && other.player.is_some())
                || other.waiting.as_ref().is_some_and(|queued| {
                    tokens += 1;
                    queued.token == connection.token || {
                        addresses += 1;
                        other.address == address
                    }
                })
        }));
        game.peers.get_mut(&peer).unwrap().waiting = Some(connection);
        order.push_back(peer);
    }
    let scan = start.elapsed();
    let start = Instant::now();
    for &peer in game.waiting_order.iter().step_by(2) {
        order.retain(|id| {
            scans += 1;
            *id != peer
        });
    }
    let retain = start.elapsed();
    assert!(
        order
            .iter()
            .eq(game.waiting_order.iter().skip(1).step_by(2))
    );
    (scan, retain, addresses, tokens, scans)
}

#[tokio::test]
async fn rejected_duplicates_preserve_the_original_waiter() {
    let mut game = fixture(3).await;
    let first = prepare(&mut game, 0);
    game.queue_connect(PeerID(0), first.as_bytes());
    let second = prepare(&mut game, 1);
    let original = game.peers[&PeerID(0)].address;
    game.peers.get_mut(&PeerID(1)).unwrap().address = original;
    game.queue_connect(PeerID(1), second.as_bytes());
    assert!(!game.peers.contains_key(&PeerID(1)));
    let _ = prepare(&mut game, 2);
    game.peers.get_mut(&PeerID(2)).unwrap().token_hash = game.peers[&PeerID(0)].token_hash;
    game.queue_connect(PeerID(2), first.as_bytes());
    assert!(!game.peers.contains_key(&PeerID(2)));
    assert_eq!(game.waiting_order, [PeerID(0)]);
    let waiting = game.peers[&PeerID(0)].waiting.as_ref().unwrap();
    assert!(
        game.sessions
            .validate_pending(original, &waiting.guid, &waiting.token)
    );
}

#[tokio::test]
async fn invalidated_session_at_activation_releases_address_for_rejoin() {
    let mut game = fixture(1).await;
    let first = prepare(&mut game, 0);
    game.queue_connect(PeerID(0), first.as_bytes());
    let state = &game.peers[&PeerID(0)];
    let waiting = state.waiting.as_ref().unwrap();
    game.sessions
        .cancel_pending(state.address, &waiting.guid, &waiting.token);
    game.release_waiters();
    assert!(game.peers.is_empty());
    assert!(game.waiting_order.is_empty());
    let retry = prepare(&mut game, 0);
    game.queue_connect(PeerID(0), retry.as_bytes());
    assert_eq!(game.waiting_order, [PeerID(0)]);
}

#[tokio::test]
async fn failed_handshake_send_and_missing_slot_allow_immediate_retry() {
    for invalid_slot in [false, true] {
        let occupied = if invalid_slot {
            usize::from(control::HIGHEST_SLOT)
        } else {
            0
        };
        let mut game = fixture(occupied + 1).await;
        if invalid_slot {
            game.onesync = Some(OneSync::for_test(control::HIGHEST_SLOT.into()));
            for guid in 1..=occupied {
                game.sessions
                    .admit(Ipv4Addr::LOCALHOST.into(), guid as u64, guid.to_string())
                    .unwrap();
            }
            assert!(control::slot_id((occupied + 1) as u16, false).is_none());
        }
        let peer = PeerID(occupied);
        let body = prepare(&mut game, occupied);
        game.queue_connect(peer, body.as_bytes());
        assert_eq!(game.waiting_order, [peer]);
        game.release_waiters();
        assert_eq!(game.sessions.connected_count(), 0);
        assert!(game.peers.is_empty());
        assert!(game.player_peers.is_empty());
        assert!(game.waiting_order.is_empty());
        let retry = prepare(&mut game, occupied);
        game.queue_connect(peer, retry.as_bytes());
        assert_eq!(game.waiting_order, [peer]);
    }
}

#[tokio::test]
async fn active_address_is_reserved_until_disconnect() {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = socket.local_addr().unwrap();
    let mut game = host_with_socket(socket, 2);
    let token = game
        .sessions
        .admit(address.ip(), 1, "First".into())
        .unwrap();
    let client = tokio::spawn(async move {
        let (mut client, _) =
            crate::server::transport::tests::connect_client(address, &token, 1).await;
        client.flush();
        client
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        while game.sessions.connected_count() == 0 {
            game.service().unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    let _client = client.await.unwrap();
    let original = game.player_peers[&1];
    let remote = game.peers[&original].address;
    let other = PeerID(1);
    assert_ne!(original, other);
    let body = prepare(&mut game, other.0);
    game.peers.get_mut(&other).unwrap().address = remote;
    game.queue_connect(other, body.as_bytes());
    assert!(!game.peers.contains_key(&other));
    assert_eq!(game.sessions.connected_count(), 1);
    game.disconnect(original);
    assert_eq!(game.sessions.connected_count(), 0);
    let body = prepare(&mut game, other.0);
    game.peers.get_mut(&other).unwrap().address = remote;
    game.queue_connect(other, body.as_bytes());
    assert_eq!(game.waiting_order, [other]);
}
