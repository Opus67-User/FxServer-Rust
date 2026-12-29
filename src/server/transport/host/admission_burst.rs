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

#[tokio::test]
async fn silent_peers_are_dropped_after_a_minute() {
    let mut game = fixture(2).await;
    for (index, silence) in [(0, 59), (1, 61)] {
        prepare(&mut game, index);
        game.peers.get_mut(&PeerID(index)).unwrap().last_packet -= Duration::from_secs(silence);
    }
    game.update_peers(None);
    assert!(game.peers.contains_key(&PeerID(0)));
    assert!(!game.peers.contains_key(&PeerID(1)));
}
