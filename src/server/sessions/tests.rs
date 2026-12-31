use super::*;
use std::net::Ipv4Addr;

#[test]
fn remote_sessions_require_online_mode_and_keep_the_original_ip() {
    let ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    let sessions = Sessions::default();
    assert!(sessions.admit(ip, 42, "Remote".into()).is_err());
    let sessions = sessions.with_online(true);
    let token = sessions.admit(ip, 42, "Remote".into()).unwrap();
    assert!(!sessions.authorizes_http(other, &token));
    assert!(sessions.authorizes_http(ip, &token));
    assert!(
        sessions
            .connect(SocketAddr::new(other, 30121), "42", &token)
            .is_none()
    );
    assert!(
        sessions
            .connect(SocketAddr::new(ip, 30121), "42", &token)
            .is_some()
    );
}

#[test]
fn trusted_proxies_match_sessions_by_token_and_strangers_do_not() {
    let state = StartupState::new(&crate::config::ServerConfig::default());
    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"10.1.0.0/16");
    let client = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let stranger = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    let proxy = IpAddr::V4(Ipv4Addr::new(10, 1, 0, 9));
    let sessions = Sessions::default()
        .with_online(true)
        .with_proxies(state.clone());
    let token = sessions.admit(client, 42, "Remote".into()).unwrap();
    let hash = rage_hash(token.bytes());

    assert!(sessions.authorizes_http(client, &token));
    assert!(sessions.authorizes_http(proxy, &token));
    assert!(!sessions.authorizes_http(proxy, "unknown"));
    assert!(!sessions.authorizes_http(stranger, &token));
    assert!(sessions.allows_token_hash(hash, SocketAddr::new(proxy, 30121)));
    assert!(!sessions.allows_token_hash(hash, SocketAddr::new(stranger, 30121)));
    assert!(!sessions.validate_pending(SocketAddr::new(proxy, 30121), "43", &token));

    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"");
    assert!(!sessions.authorizes_http(proxy, &token));
    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"10.1.0.0/16");
    let peer = SocketAddr::new(proxy, 30121);
    assert!(sessions.connect(peer, "42", &token).is_some());
    assert!(!sessions.allows_token_hash(hash, SocketAddr::new(proxy, 30122)));
    assert!(sessions.voice_snapshot(1, proxy, "Remote").is_some());
    assert!(sessions.voice_snapshot(1, stranger, "Remote").is_none());
}

#[test]
fn a_session_opened_through_a_proxy_accepts_the_direct_game_connection() {
    let sessions = Sessions::default().with_online(true);
    let proxy = IpAddr::V4(Ipv4Addr::new(10, 1, 0, 9));
    let client = SocketAddr::from(([192, 0, 2, 1], 30121));
    let identity = PlayerIdentity {
        commerce: Default::default(),
        identifiers: Arc::default(),
        tokens: Arc::default(),
    };
    let pending = sessions
        .reserve_connecting(proxy, true, 42, "Remote".into(), identity.clone())
        .unwrap();
    assert_eq!(
        sessions.card_source(client.ip(), &pending.card_token),
        Some(pending.id)
    );
    let token = sessions
        .admit_with_source(proxy, 42, "Remote".into(), identity, Some(&pending), None)
        .unwrap();
    assert!(sessions.connect(client, "43", &token).is_none());
    assert!(sessions.connect(client, "42", &token).is_some());
}

#[test]
fn keeps_a_dropped_network_id_reserved_until_transport_cleanup() {
    let sessions = Sessions::default();
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let first = SocketAddr::new(ip, 30121);
    let token = sessions.admit(ip, 42, "First".into()).unwrap();
    assert_eq!(sessions.connect(first, "42", &token).unwrap().0, 1);
    let original = sessions.connected_snapshot(1).unwrap();

    assert!(sessions.begin_drop(&original));
    assert!(!sessions.begin_drop(&original));
    sessions.disconnect(first, 1);
    assert!(sessions.has_player(1));
    sessions.finish_drop(original.clone(), b"Dropped.".to_vec());
    assert_eq!(original.id(), None);
    assert!(sessions.admit(ip, 43, "Second".into()).is_err());
    let Some(PlayerUpdate::Dropped {
        player,
        reason,
        slot_index,
    }) = sessions.take_player_updates().pop_front()
    else {
        panic!("missing pending drop");
    };
    assert_eq!(reason, b"Dropped.");
    assert!(player.same_session(&original));

    sessions.release_dropped_slot(slot_index);
    let second = SocketAddr::new(ip, 30122);
    let token = sessions.admit(ip, 43, "Second".into()).unwrap();
    assert_eq!(sessions.connect(second, "43", &token).unwrap().0, 1);
    assert!(!sessions.begin_drop(&original));
    assert_eq!(sessions.player_name(1).as_deref(), Some("Second"));
}

#[test]
fn tracks_last_message_online_time_and_peer_ping_independently() {
    let sessions = Sessions::default();
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let peer = SocketAddr::new(ip, 30121);
    let other_port = SocketAddr::new(ip, 30122);
    let token = sessions.admit(ip, 42, "Local".into()).unwrap();
    assert_eq!(sessions.player_ping(1), None);
    assert_eq!(sessions.player_last_message(1), None);
    assert_eq!(sessions.player_time_online(1), None);
    assert!(sessions.connect(peer, "42", &token).is_some());

    let now = Instant::now();
    {
        let mut entries = sessions.live_entries();
        let session = entries.slots[0].as_mut().unwrap();
        session.first_seen = now - Duration::from_secs(8);
        session.last_seen = now - Duration::from_secs(3);
    }
    let statistics = PeerStatistics([32_768, 4_096, u32::MAX, 32, 3, 31, 4, 150]);
    sessions.update_player_peer_statistics([(1, peer, statistics)]);
    sessions.update_player_peer_statistics([(1, other_port, PeerStatistics::default())]);
    assert_eq!(sessions.player_ping(1), Some(32));
    let snapshot = sessions.player_peer_statistics(1).unwrap();
    for (index, expected) in statistics.0.into_iter().enumerate() {
        assert_eq!(snapshot.value(index as u8), Some(expected as i32));
    }
    assert!(sessions.player_last_message(1).unwrap() >= 3000);
    assert_eq!(sessions.player_time_online(1), Some(5));

    assert!(sessions.touch(peer, 1));
    assert!(sessions.player_time_online(1).unwrap() >= 8);
    sessions.disconnect(peer, 1);
    assert_eq!(sessions.player_ping(1), None);
    assert_eq!(sessions.player_last_message(1), None);
    assert_eq!(sessions.player_time_online(1), None);
}

#[test]
fn binds_token_to_guid_and_peer_until_disconnect() {
    let sessions = Sessions::default();
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let peer = SocketAddr::new(ip, 30121);
    let other_port = SocketAddr::new(ip, 30122);
    let remote_ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    assert!(sessions.admit(remote_ip, 42, "Remote".into()).is_err());
    let token = sessions.admit(ip, 42, "Local".into()).unwrap();
    assert_eq!(token.len(), 36);
    let collision = format!("\0{token}");
    assert_eq!(rage_hash(collision.bytes()), rage_hash(token.bytes()));
    assert!(!sessions.authorizes_http(ip, &collision));
    assert!(sessions.authorizes_http(ip, &token));
    assert!(!sessions.authorizes_http(remote_ip, &token));
    let hash = rage_hash(token.bytes());
    assert!(sessions.allows_token_hash(hash, peer));
    assert!(!sessions.allows_token_hash(hash, SocketAddr::new(remote_ip, 30121)));
    assert!(!sessions.validate_pending(peer, "41", &token));
    assert!(sessions.validate_pending(peer, "42", &token));
    assert_eq!(sessions.connected_count(), 0);
    assert_eq!(sessions.player_guid(1), None);
    assert_eq!(sessions.player_endpoint(1), None);
    assert_eq!(sessions.player_tokens(1), None);
    assert_eq!(sessions.player_identifiers(1), None);
    assert_eq!(sessions.connect(peer, "41", &token), None);
    assert_eq!(
        sessions.connect(peer, "42", &token),
        Some((1, "Local".into()))
    );
    assert_eq!(sessions.player_guid(1).as_deref(), Some("42"));
    assert_eq!(sessions.player_endpoint(1).as_deref(), Some("127.0.0.1"));
    assert_eq!(&*sessions.player_identifiers(1).unwrap(), ["ip:127.0.0.1"]);
    assert!(!sessions.allows_token_hash(hash, other_port));
    assert_eq!(sessions.connect(other_port, "42", &token), None);
    assert!(!sessions.touch(other_port, 1));
    assert!(sessions.touch(peer, 1));
    assert!(sessions.admit(ip, 42, "Local".into()).is_err());

    sessions.disconnect(peer, 1);
    assert_eq!(sessions.player_guid(1), None);
    assert_eq!(sessions.player_endpoint(1), None);
    assert_eq!(sessions.player_identifiers(1), None);
    assert!(!sessions.authorizes_http(ip, &token));
    assert!(sessions.admit(ip, 42, "Local".into()).is_ok());
}

#[test]
fn revokes_dropping_player_token_before_removing_the_registry_entry() {
    let sessions = Sessions::new(1);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let peer = SocketAddr::new(ip, 30121);
    let token = sessions.admit(ip, 101, "Alpha".into()).unwrap();
    let hash = rage_hash(token.bytes());
    assert_eq!(
        sessions.connect(peer, "101", &token),
        Some((1, "Alpha".into()))
    );

    assert!(sessions.authorizes_http(ip, &token));
    assert!(sessions.allows_token_hash(hash, peer));
    let dropping = sessions.begin_transport_drop(1, peer).unwrap();
    assert!(sessions.player_snapshot().is_empty());
    assert_eq!(sessions.connected_count(), 0);
    assert_eq!(sessions.player_name(1).as_deref(), Some("Alpha"));
    assert!(!sessions.authorizes_http(ip, &token));
    assert!(!sessions.allows_token_hash(hash, peer));
    assert_eq!(sessions.connect(peer, "101", &token), None);

    sessions.disconnect_snapshot(&dropping);
    assert!(sessions.live_entries().by_token_hash.is_empty());
    assert_eq!(sessions.player_name(1), None);
    let replacement = sessions.admit(ip, 101, "Beta".into()).unwrap();
    assert_eq!(
        sessions.connect(peer, "101", &replacement),
        Some((1, "Beta".into()))
    );
    sessions.disconnect_snapshot(&dropping);
    assert_eq!(sessions.player_name(1).as_deref(), Some("Beta"));
}

#[test]
fn allocates_new_onesync_ids_when_a_slot_is_reused_and_skips_active_ids_at_wrap() {
    let sessions = Sessions::new(2);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let first = SocketAddr::new(ip, 30121);
    let second = SocketAddr::new(ip, 30122);
    let connect = |peer, guid: u64| {
        let token = sessions.admit(ip, guid, format!("Player {guid}")).unwrap();
        sessions
            .connect_session(peer, &guid.to_string(), &token, true)
            .unwrap()
    };
    let alpha = connect(first, 101);
    let beta = connect(second, 102);
    assert_eq!((alpha.identity.net_id(), alpha.slot_index), (1, 1));
    assert_eq!((beta.identity.net_id(), beta.slot_index), (2, 2));
    sessions.disconnect(second, beta.identity.net_id());
    let rejoined = connect(second, 102);
    assert_eq!((rejoined.identity.net_id(), rejoined.slot_index), (3, 2));
    assert_eq!(sessions.player_name(2), None);
    assert_eq!(sessions.player_name(3).as_deref(), Some("Player 102"));
    sessions.update_player_peer_statistics([(
        3,
        second,
        PeerStatistics([0, 0, 0, 35, 0, 0, 0, 0]),
    )]);
    assert_eq!(sessions.player_ping(3), Some(35));
    assert_eq!(
        sessions
            .rename_player(3, "Rejoined".into(), "fixture")
            .as_deref(),
        Some("Player 102")
    );
    assert!(sessions.begin_drop(&rejoined.identity));
    sessions.finish_drop(rejoined.identity, b"Stopped.".to_vec());
    assert!(sessions.admit(ip, 103, "Player 103".into()).is_err());
    let Some(PlayerUpdate::Dropped { slot_index, .. }) = sessions.take_player_updates().pop_back()
    else {
        panic!("missing pending drop");
    };
    assert_eq!(slot_index, 1);
    sessions.release_dropped_slot(slot_index);
    sessions.live_entries().next_net_id = u16::MAX - 1;
    let last = connect(second, 103);
    assert_eq!((last.identity.net_id(), last.slot_index), (u16::MAX - 1, 2));
    sessions.disconnect(second, last.identity.net_id());
    let wrapped = connect(second, 104);
    assert_eq!((wrapped.identity.net_id(), wrapped.slot_index), (2, 2));
    assert_eq!(sessions.player_name(1).as_deref(), Some("Player 101"));
}

#[test]
fn assigns_distinct_slots_and_reuses_only_a_released_slot() {
    let sessions = Sessions::new(2);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let first = SocketAddr::new(ip, 30121);
    let second = SocketAddr::new(ip, 30122);
    let third = SocketAddr::new(ip, 30123);

    assert_eq!(sessions.capacity(), 2);
    let alpha = sessions.admit(ip, 101, "Alpha".into()).unwrap();
    let beta = sessions.admit(ip, 102, "Beta".into()).unwrap();
    assert_ne!(alpha, beta);
    assert!(sessions.admit(ip, 103, "Gamma".into()).is_err());
    assert_eq!(sessions.connected_count(), 0);

    assert_eq!(
        sessions.connect(second, "102", &beta),
        Some((2, "Beta".into()))
    );
    assert_eq!(
        sessions.connect(first, "101", &alpha),
        Some((1, "Alpha".into()))
    );
    assert!(sessions.admit(ip, 101, "Duplicate".into()).is_err());
    assert_eq!(
        sessions.connect(first, "101", &alpha),
        Some((1, "Alpha".into()))
    );
    assert_eq!(sessions.connect(first, "102", &beta), None);
    assert_eq!(
        sessions.connected_players(),
        vec![(1, "Alpha".into()), (2, "Beta".into())]
    );
    assert_eq!(sessions.connected_count(), 2);
    let snapshot = sessions.player_snapshot();
    assert_eq!(
        snapshot
            .iter()
            .filter_map(PlayerSnapshot::id)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );

    sessions.disconnect(first, 2);
    assert_eq!(sessions.connected_count(), 2);
    sessions.disconnect(first, 1);
    assert_eq!(sessions.connected_players(), vec![(2, "Beta".into())]);
    assert!(!sessions.authorizes_http(ip, &alpha));
    assert!(sessions.authorizes_http(ip, &beta));

    let gamma = sessions.admit(ip, 103, "Gamma".into()).unwrap();
    let hash = rage_hash(gamma.bytes());
    assert!(!sessions.allows_token_hash(hash, second));
    assert!(sessions.allows_token_hash(hash, third));
    assert_eq!(sessions.connect(second, "103", &gamma), None);
    assert_eq!(
        sessions.connect(third, "103", &gamma),
        Some((1, "Gamma".into()))
    );
    assert_eq!(
        sessions.connected_players(),
        vec![(1, "Gamma".into()), (2, "Beta".into())]
    );
    assert_eq!(snapshot[0].id(), None);
    assert_eq!(snapshot[1].id(), Some(2));
    assert_eq!(sessions.player_name(1).as_deref(), Some("Gamma"));
}

#[test]
fn signed_identifiers_follow_the_reservation_and_expire_with_the_peer() {
    let sessions = Sessions::default();
    let peer: SocketAddr = "127.0.0.1:30121".parse().unwrap();
    let ids: Arc<[String]> = Arc::from([
        "license:fixture".into(),
        "steam:1234".into(),
        "ip:127.0.0.1".into(),
    ]);
    let tokens: Arc<[String]> = Arc::from(["first".into(), "second".into()]);
    let identity = PlayerIdentity {
        commerce: Default::default(),
        identifiers: ids.clone(),
        tokens: tokens.clone(),
    };
    let pending = sessions
        .reserve_connecting(peer.ip(), false, 42, "Test".into(), identity.clone())
        .unwrap();
    let temporary = pending.id;
    assert!(sessions.has_player(temporary));
    assert_eq!(sessions.player_tokens(temporary), Some(tokens.clone()));
    assert_eq!(sessions.player_identifiers(temporary).as_ref(), Some(&ids));
    let token = sessions
        .admit_with_source(peer.ip(), 42, "Test".into(), identity, Some(&pending), None)
        .unwrap();
    drop(pending);
    assert!(sessions.has_player(temporary));
    assert_eq!(sessions.player_tokens(temporary), Some(tokens.clone()));
    assert_eq!(sessions.player_identifiers(temporary).as_ref(), Some(&ids));
    sessions.connect(peer, "42", &token).unwrap();
    assert!(!sessions.has_player(temporary));
    assert!(sessions.player_identifiers(temporary).is_none());
    let snapshot = sessions.connected_snapshot(1).unwrap();
    assert_eq!(sessions.player_tokens(1), Some(tokens));
    assert_eq!(sessions.player_identifiers(1), Some(ids.clone()));
    assert_eq!(sessions.command_principals(&snapshot), Some((1, ids)));
    sessions.disconnect(peer, 1);
    assert!(sessions.player_tokens(1).is_none());
    assert!(sessions.player_identifiers(1).is_none());
    assert!(sessions.command_principals(&snapshot).is_none());
}

#[test]
fn rotates_pending_tokens_and_expires_unused_capacity() {
    let sessions = Sessions::new(2);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let other_ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
    let peer = SocketAddr::new(ip, 30121);

    let pending = sessions.admit(ip, 101, "Pending".into()).unwrap();
    assert!(
        sessions
            .admit(other_ip, 101, "Different IP".into())
            .is_err()
    );
    let replacement = sessions.admit(ip, 101, "Replacement".into()).unwrap();
    assert!(!sessions.authorizes_http(ip, &pending));
    assert_eq!(sessions.live_entries().by_token_hash.len(), 1);
    assert!(!sessions.allows_token_hash(rage_hash(pending.bytes()), peer));
    assert!(sessions.authorizes_http(ip, &replacement));

    let expired = sessions.admit(ip, 102, "Expires".into()).unwrap();
    {
        let mut entries = sessions.live_entries();
        entries.slots[1].as_mut().unwrap().expires = Instant::now();
        entries.track_expiry(Instant::now());
    }

    assert!(!sessions.authorizes_http(ip, &expired));
    assert_eq!(sessions.live_entries().by_token_hash.len(), 1);
    assert!(sessions.admit(ip, 103, "New".into()).is_ok());
    assert_eq!(
        sessions.connect(peer, "101", &replacement),
        Some((1, "Replacement".into()))
    );
    {
        let mut entries = sessions.live_entries();
        entries.slots[0].as_mut().unwrap().expires = Instant::now();
        entries.track_expiry(Instant::now());
    }
    assert!(!sessions.touch(peer, 1));
    assert!(sessions.connected_players().is_empty());
}

#[test]
fn earlier_connected_expiry_is_recomputed_after_extension_and_slot_reuse() {
    let sessions = Sessions::new(2);
    let peer = SocketAddr::from(([127, 0, 0, 1], 30121));
    let first = sessions.admit(peer.ip(), 1, "first".into()).unwrap();
    let second = sessions.admit(peer.ip(), 2, "other".into()).unwrap();
    let (id, _) = sessions.connect(peer, "1", &first).unwrap();
    let mut registry = sessions.live_entries();
    let first_expiry = registry.slots[0].as_ref().unwrap().expires;
    assert_eq!(registry.next_expiry, Some(first_expiry));
    let later = first_expiry + Duration::from_secs(2);
    registry.slots[0].as_mut().unwrap().expires = later;
    registry.expire(first_expiry);
    assert_eq!(registry.next_expiry, Some(later));
    registry.expire(later);
    assert!(!registry.by_id.contains_key(&id));
    drop(registry);
    assert!(sessions.authorizes_http(peer.ip(), &second));
    let third = sessions.admit(peer.ip(), 3, "new".into()).unwrap();
    assert!(sessions.connect(peer, "3", &third).is_some());
    assert!(!sessions.authorizes_http(peer.ip(), &first));
}

#[test]
fn an_active_download_keeps_the_session() {
    let sessions = Sessions::new(1);
    let peer: SocketAddr = "127.0.0.1:41000".parse().unwrap();
    let token = sessions.admit(peer.ip(), 42, "First".into()).unwrap();
    let soon = Instant::now() + Duration::from_millis(300);
    {
        let mut entries = sessions.entries.lock().unwrap();
        entries.slots[0].as_mut().unwrap().expires = soon;
        entries.next_expiry = Some(soon);
    }
    for request in 0..5 {
        assert!(
            sessions.authorizes_http(peer.ip(), &token),
            "request {request} was refused although the client kept downloading"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(sessions.validate_pending(peer, "42", &token));
}
