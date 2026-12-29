use super::*;

fn assert_player_event(packet: &Packet, event: &[u8], id: u16, name: &str) {
    assert_slot_event(packet, event, id, name, u32::MAX);
}

fn claim_host(client: &mut Host<StdUdpSocket>, peer: PeerID, base: u32) {
    client
        .peer_mut(peer)
        .send(GAME_CHANNEL, &message("msgIHost", &[&base.to_le_bytes()]))
        .unwrap();
    client.flush();
}

async fn assert_host_change(client: &mut Host<StdUdpSocket>, id: u16, base: u32) {
    let (channel, packet) = next_kind(client, packet_type("msgIHost")).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(packet.data(), host_change(id, base).data());
}

async fn assert_waiting(client: &mut Host<StdUdpSocket>) {
    assert!(
        tokio::time::timeout(Duration::from_millis(100), next_packet(client))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn admits_two_onesync_peers_without_electing_a_legacy_host() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );

    let (mut first, first_peer) = connect_client(server_address, &first, 42).await;
    let (mut second, _) = connect_client(server_address, &second, 43).await;
    for (client, id, slot, range_start) in [(&mut first, 1, 128, 0), (&mut second, 2, 127, 64)] {
        let (channel, connect_ok) = next_kind(client, HANDSHAKE).await;
        assert_eq!(channel, GAME_CHANNEL);
        let (_, fields) = read_message(connect_ok.data()).unwrap();
        let text = std::str::from_utf8(fields).unwrap();
        let timestamp = text.strip_prefix(&format!(" {id} -1 -1 {slot} ")).unwrap();
        assert!(timestamp.parse::<u64>().is_ok());

        let (channel, ids) = next_kind(client, packet_type("msgObjectIds")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(
            read_message(ids.data()).unwrap().1,
            [1, 0, range_start, 0, 63, 0]
        );
    }

    let request = [1, 2, 3, 4, 5, 6, 7, 8];
    first
        .peer_mut(first_peer)
        .send(DATA_CHANNEL, &message("msgTimeSyncReq", &[&request]))
        .unwrap();
    first.flush();
    let (channel, reply) = next_kind(&mut first, packet_type("msgTimeSync")).await;
    assert_eq!(channel, DATA_CHANNEL);
    let (_, reply) = read_message(reply.data()).unwrap();
    assert_eq!(reply.len(), 12);
    assert_eq!(reply[..8], request);
    assert_eq!(sessions.connected_count(), 2);
    task.abort();
}

#[tokio::test]
async fn admits_all_local_onesync_slots_and_grants_distinct_objects() {
    let capacity = crate::config::MAX_LOCAL_ONESYNC_CLIENTS;
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let address = server.local_addr().unwrap();
    let sessions = Sessions::new(capacity);
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(capacity)))
            .run(
                server,
                Discovery::new("OneSync", "", "", capacity.to_string(), 0),
            ),
    );
    let mut clients = Vec::new();
    for id in 1..=capacity {
        let guid = u64::from(id);
        let token = sessions
            .admit(local.into(), guid, format!("Client {id}"))
            .unwrap();
        let (mut client, _) = connect_client(address, &token, guid).await;
        let (_, response) = next_kind(&mut client, HANDSHAKE).await;
        let (_, fields) = read_message(response.data()).unwrap();
        let slot = 129 - id;
        assert!(
            std::str::from_utf8(fields)
                .unwrap()
                .starts_with(&format!(" {id} -1 -1 {slot} "))
        );
        let (_, ids) = next_kind(&mut client, packet_type("msgObjectIds")).await;
        let [low, high] = ((id - 1) * 64).to_le_bytes();
        assert_eq!(
            read_message(ids.data()).unwrap().1,
            [1, 0, low, high, 63, 0]
        );
        let (channel, clones) = next_kind(&mut client, packet_type("msgPackedClones")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert!(read_message(clones.data()).unwrap().1.len() > 8);
        clients.push(client);
    }
    assert_eq!(sessions.connected_count(), capacity as usize);
    assert!(
        sessions
            .admit(local.into(), u64::from(capacity) + 1, "Extra".into())
            .is_err()
    );
    task.abort();
}

#[tokio::test]
async fn routes_between_two_real_enet_peers_and_allows_host_migration() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(2);
    let first_token = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
        server,
        Discovery::new("Test", "Test", "Test", "2".into(), 0),
    ));

    let (mut first, first_peer) = connect_client(server_address, &first_token, 42).await;
    let (channel, first_handshake) = next_kind(&mut first, HANDSHAKE).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(first_handshake.data(), b"\x01\0\0\0 1 -1 -1 -1 -1");
    let (channel, frame) = next_kind(&mut first, packet_type("msgFrame")).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(read_message(frame.data()).unwrap().1, &[0; 6]);
    for _ in 0..2 {
        let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
        assert_player_event(&event, b"onPlayerJoining\0", 1, "First");
    }
    let (mut second, second_peer) = connect_client(server_address, &second_token, 43).await;
    second
        .peer_mut(second_peer)
        .send(DATA_CHANNEL, &message("msgEnd", &[]))
        .unwrap();
    assert_waiting(&mut second).await;
    assert_eq!(sessions.connected_players(), [(1, "First".into())]);
    assert_eq!(sessions.legacy_host_id(), None);

    claim_host(&mut first, first_peer, 123);
    assert_host_change(&mut first, 1, 123).await;
    assert_eq!(sessions.legacy_host_id(), Some(1));
    let (channel, second_handshake) = next_kind(&mut second, HANDSHAKE).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(second_handshake.data(), b"\x01\0\0\0 2 1 123 -1 -1");
    let (_, second_event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
    assert_player_event(&second_event, b"onPlayerJoining\0", 2, "Second");
    let (_, first_announcement) = next_kind(&mut second, packet_type("msgNetEvent")).await;
    assert_player_event(&first_announcement, b"onPlayerJoining\0", 2, "Second");
    let mut known_ids = Vec::new();
    for _ in 0..2 {
        let (_, event) = next_kind(&mut second, packet_type("msgNetEvent")).await;
        let body = read_message(event.data()).unwrap().1;
        let id = rmp_serde::from_slice::<(u16, String, u32)>(&body[20..])
            .unwrap()
            .0;
        let name = if id == 1 { "First" } else { "Second" };
        assert_player_event(&event, b"onPlayerJoining\0", id, name);
        known_ids.push(id);
    }
    known_ids.sort_unstable();
    assert_eq!(known_ids, [1, 2]);

    for (destination, payload) in [
        (1, b"no loopback".as_slice()),
        (999, b"no broadcast".as_slice()),
        (2, b"".as_slice()),
        (2, b"live".as_slice()),
    ] {
        let request = message(
            "msgRoute",
            &[&u16::to_le_bytes(destination), &[255, 255], payload],
        );
        first
            .peer_mut(first_peer)
            .send(DATA_CHANNEL, &request)
            .unwrap();
    }
    first.flush();
    let (channel, routed) = next_kind(&mut second, packet_type("msgRoute")).await;
    assert_eq!(channel, DATA_CHANNEL);
    assert_eq!(read_message(routed.data()).unwrap().1, b"\x01\0\x04\0live");
    second
        .peer_mut(second_peer)
        .send(
            DATA_CHANNEL,
            &message("msgRoute", &[&1_u16.to_le_bytes(), &[0, 0], b"back"]),
        )
        .unwrap();
    second.flush();
    let (channel, routed) = next_kind(&mut first, packet_type("msgRoute")).await;
    assert_eq!(channel, DATA_CHANNEL);
    assert_eq!(read_message(routed.data()).unwrap().1, b"\x02\0\x04\0back");

    first
        .peer_mut(first_peer)
        .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
        .unwrap();
    first.flush();
    assert_host_change(&mut second, u16::MAX, u32::from(u16::MAX)).await;
    assert_eq!(sessions.legacy_host_id(), None);
    let (channel, event) = next_kind(&mut second, packet_type("msgNetEvent")).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_player_event(&event, b"onPlayerDropped\0", 1, "First");
    assert!(!sessions.authorizes_http(local.into(), &first_token));
    assert!(sessions.authorizes_http(local.into(), &second_token));

    claim_host(&mut second, second_peer, 456);
    assert_host_change(&mut second, 2, 456).await;
    assert_eq!(sessions.legacy_host_id(), Some(2));

    server_task.abort();
    assert!(server_task.await.unwrap_err().is_cancelled());
    assert_eq!(sessions.legacy_host_id(), None);
}

#[tokio::test]
async fn enough_votes_replace_the_legacy_host() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(4);
    let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
        server,
        Discovery::new("Test", "Test", "Test", "4".into(), 0),
    ));
    let mut clients = Vec::new();
    for ticket in 42..46 {
        let token = sessions.admit(local.into(), ticket, "Voter".into());
        let (mut client, peer) = connect_client(server_address, &token.unwrap(), ticket).await;
        next_kind(&mut client, HANDSHAKE).await;
        if ticket == 42 {
            claim_host(&mut client, peer, 1);
            assert_host_change(&mut client, 1, 1).await;
        }
        clients.push((client, peer));
    }
    for (index, (client, peer)) in clients.iter_mut().enumerate() {
        let target = if index == 0 { 2_u16 } else { 1 };
        let route = message("msgRoute", &[&target.to_le_bytes(), &[0, 0], b"route"]);
        client.peer_mut(*peer).send(DATA_CHANNEL, &route).unwrap();
        client.flush();
    }
    for _ in 1..4 {
        next_kind(&mut clients[0].0, packet_type("msgRoute")).await;
    }
    next_kind(&mut clients[1].0, packet_type("msgRoute")).await;

    let vote = |(client, peer): &mut (Host<StdUdpSocket>, PeerID), id: u32, base: u32| {
        let vote = message("msgHeHost", &[&id.to_le_bytes(), &base.to_le_bytes()]);
        client.peer_mut(*peer).send(GAME_CHANNEL, &vote).unwrap();
        client.flush();
    };
    for id in [1, 9, u32::MAX, 2] {
        vote(&mut clients[2], id, 5);
        vote(&mut clients[2], id, 5);
        if id != 2 {
            let (client, peer) = &mut clients[2];
            let sync = message("msgTimeSyncReq", &[&[0; 8]]);
            client.peer_mut(*peer).send(GAME_CHANNEL, &sync).unwrap();
            client.flush();
            next_kind(client, packet_type("msgTimeSync")).await;
            assert_eq!(sessions.legacy_host_id(), Some(1));
        }
    }
    for (client, _) in &mut clients {
        assert_host_change(client, 2, 5).await;
    }
    assert_eq!(sessions.legacy_host_id(), Some(2));
    vote(&mut clients[3], 3, 7);
    assert_eq!(sessions.legacy_host_id(), Some(2));
    vote(&mut clients[1], 3, 7);
    assert_host_change(&mut clients[3].0, 3, 7).await;
    assert_eq!(sessions.legacy_host_id(), Some(3));
    server_task.abort();
}

#[tokio::test]
async fn promotes_waiters_in_order_when_the_first_peer_quits_before_election() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(3);
    let first_token = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let third_token = sessions.admit(local.into(), 44, "Third".into()).unwrap();
    let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
        server,
        Discovery::new("Test", "Test", "Test", "3".into(), 0),
    ));

    let (mut first, first_peer) = connect_client(server_address, &first_token, 42).await;
    next_kind(&mut first, HANDSHAKE).await;
    let (mut second, second_peer) = connect_client(server_address, &second_token, 43).await;
    assert_waiting(&mut second).await;
    let (mut third, _) = connect_client(server_address, &third_token, 44).await;
    assert_waiting(&mut third).await;

    first
        .peer_mut(first_peer)
        .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
        .unwrap();
    first.flush();
    let (channel, handshake) = next_kind(&mut second, HANDSHAKE).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(handshake.data(), b"\x01\0\0\0 2 -1 -1 -1 -1");
    assert_waiting(&mut third).await;
    assert!(!sessions.authorizes_http(local.into(), &first_token));
    assert_eq!(sessions.connected_players(), [(2, "Second".into())]);

    claim_host(&mut second, second_peer, 456);
    let (channel, handshake) = next_kind(&mut third, HANDSHAKE).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(handshake.data(), b"\x01\0\0\0 3 2 456 -1 -1");

    server_task.abort();
    assert!(server_task.await.unwrap_err().is_cancelled());
}
