use super::*;
use crate::server::{discovery::Discovery, transport::Transport, voice::crypt::Crypt};
use tokio::net::UdpSocket;

struct Peer {
    tcp: Client,
    udp: UdpSocket,
    crypt: Crypt,
}

impl Peer {
    async fn connect(address: SocketAddr, connector: &TlsConnector, name: &str) -> Result<Self> {
        let mut tcp = Client::connect(address, connector, name).await?;
        let keys = CryptSetup::decode(tcp.next(CRYPT_SETUP).await?.as_slice())?;
        let crypt = Crypt::new(
            keys.key.try_into().unwrap(),
            keys.client_nonce.try_into().unwrap(),
            keys.server_nonce.try_into().unwrap(),
        );
        tcp.next(SERVER_SYNC).await?;
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        udp.connect(address).await?;
        Ok(Self { tcp, udp, crypt })
    }

    async fn receive(&mut self) -> Result<Vec<u8>> {
        let mut buffer = [0; 1024];
        let size = timeout(Duration::from_secs(2), self.udp.recv(&mut buffer)).await??;
        self.crypt.open(&buffer[..size]).context("bad UDP payload")
    }

    async fn probe(&mut self) -> Result<()> {
        for seq in 1..=4 {
            let ping = [0x20, seq];
            self.udp.send(&self.crypt.seal(&ping)).await?;
            assert_eq!(self.receive().await?, ping);
        }
        self.tcp
            .write(
                PING,
                Ping {
                    timestamp: Some(777),
                    good: Some(4),
                },
            )
            .await?;
        let pong = Ping::decode(self.tcp.next(PING).await?.as_slice())?;
        assert_eq!((pong.timestamp, pong.good), (Some(777), Some(4)));
        Ok(())
    }
}

#[tokio::test]
async fn mumble_udp_shares_the_game_port_and_routes_in_both_directions() -> Result<()> {
    let local = Ipv4Addr::LOCALHOST;
    let mut config = GameConfig::default();
    config.bind = (local, 0).into();
    let mut bound = crate::server::endpoints::Bound::bind(&config).await?;
    let listener = bound.tcp.pop().unwrap();
    let address = listener.local_addr()?;
    let socket = bound.udp.pop().unwrap();
    assert_eq!(socket.local_addr()?, address);
    let (acceptor, certificate) = tls(false)?;
    let mut roots = RootCertStore::empty();
    roots.add(certificate)?;
    let connector = TlsConnector::from(Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ));
    let voice = Voice::default();
    let sessions = Sessions::new(2).with_voice(Some(voice.clone()));
    let first_game = SocketAddr::from((local, 40001));
    assert_eq!(admit(&sessions, first_game, 101, "First")?, 1);
    assert_eq!(
        admit(&sessions, SocketAddr::from((local, 40002)), 102, "Second")?,
        2
    );
    let listener = crate::server::endpoints::PeerBlocks::default()
        .listener(listener, StartupState::new(&config));
    let mixed = MixedListener::new(listener, Some((sessions.clone(), voice.clone())), acceptor);
    let server = tokio::spawn(async move { mixed.test_server(Router::new()).await });
    let discovery = Discovery::new("test", "", "", "2".into(), 1);
    let game = tokio::spawn(Transport::new(sessions.clone()).run(socket, discovery));
    let mut first = Peer::connect(address, &connector, "[1] First").await?;
    let mut second = Peer::connect(address, &connector, "[2] Second").await?;
    first.probe().await?;
    let opus = [0x80, 5, 3, 0xf8, 0xff, 0xfe];
    first.udp.send(&first.crypt.seal(&opus)).await?;
    assert_eq!(
        second.tcp.next(AUDIO).await?,
        [0x83, 1, 5, 3, 0xf8, 0xff, 0xfe]
    );
    second.probe().await?;
    let voice_packet = first.crypt.seal(&opus);
    let mut corrupt = voice_packet.clone();
    corrupt[2] ^= 1;
    first.udp.send(&corrupt).await?;
    first.udp.send(&voice_packet).await?;
    first.udp.send(&voice_packet).await?;
    assert_eq!(second.receive().await?, [0x83, 1, 5, 3, 0xf8, 0xff, 0xfe]);
    second.udp.send(&second.crypt.seal(&opus)).await?;
    assert_eq!(first.receive().await?, [0x83, 2, 5, 3, 0xf8, 0xff, 0xfe]);
    voice.set_player_muted(1, true);
    first.udp.send(&first.crypt.seal(&opus)).await?;
    first.udp.send(&first.crypt.seal(&[0x20, 6])).await?;
    assert_eq!(first.receive().await?, [0x20, 6]);
    voice.set_player_muted(1, false);
    first
        .udp
        .send(&first.crypt.seal(&[0x80, 7, 3, 0xf8, 0xff, 0xfe]))
        .await?;
    assert_eq!(second.receive().await?, [0x83, 1, 7, 3, 0xf8, 0xff, 0xfe]);
    first.tcp.write(CRYPT_SETUP, CryptSetup::default()).await?;
    let reply = CryptSetup::decode(first.tcp.next(CRYPT_SETUP).await?.as_slice())?;
    assert!(reply.key.is_empty() && reply.client_nonce.is_empty());
    assert_eq!(reply.server_nonce.len(), 16);
    for _ in 0..180 {
        first.crypt.seal(&[0x20, 0]);
    }
    first
        .tcp
        .write(
            CRYPT_SETUP,
            CryptSetup {
                client_nonce: first.crypt.send_nonce().to_vec(),
                ..Default::default()
            },
        )
        .await?;
    first.tcp.audio(8).await?;
    assert_eq!(second.receive().await?[2], 8);
    let first_route = first.udp.local_addr()?;
    assert!(!voice.state().udp_routes.contains_key(&first_route));
    second.udp.send(&second.crypt.seal(&opus)).await?;
    assert_eq!(
        first.tcp.next(AUDIO).await?,
        [0x83, 2, 5, 3, 0xf8, 0xff, 0xfe]
    );
    first.udp.send(&first.crypt.seal(&[0x20, 9])).await?;
    assert_eq!(first.receive().await?, [0x20, 9]);
    assert_eq!(voice.state().udp_routes.get(&first_route), Some(&1));
    voice
        .state()
        .players
        .get_mut(&1)
        .unwrap()
        .media
        .expire_route();
    let replacement = UdpSocket::bind((local, 0)).await?;
    replacement.connect(address).await?;
    let old_socket = std::mem::replace(&mut first.udp, replacement);
    let new_route = first.udp.local_addr()?;
    first.udp.send(&first.crypt.seal(&[0x20, 10])).await?;
    assert_eq!(first.receive().await?, [0x20, 10]);
    assert!(!voice.state().udp_routes.contains_key(&first_route));
    assert_eq!(voice.state().udp_routes.get(&new_route), Some(&1));
    first
        .tcp
        .target(vec![Target {
            session: vec![2],
            ..Default::default()
        }])
        .await?;
    first.tcp.write(CRYPT_SETUP, CryptSetup::default()).await?;
    first.tcp.next(CRYPT_SETUP).await?;
    first
        .udp
        .send(&first.crypt.seal(&[0x80 | 30, 11, 3, 0xf8, 0xff, 0xfe]))
        .await?;
    assert_eq!(second.receive().await?, [0x83, 1, 11, 3, 0xf8, 0xff, 0xfe]);
    drop(old_socket);
    for member in voice.state().players.values_mut() {
        member.media.expire_route();
    }
    let second_route = second.udp.local_addr()?;
    std::mem::swap(&mut first.udp, &mut second.udp);
    second.udp.send(&second.crypt.seal(&[0x20, 12])).await?;
    assert_eq!(second.receive().await?, [0x20, 12]);
    assert_eq!(voice.state().udp_routes.get(&new_route), Some(&2));
    assert!(!voice.state().udp_routes.contains_key(&second_route));
    first.udp.send(&first.crypt.seal(&[0x20, 13])).await?;
    assert_eq!(first.receive().await?, [0x20, 13]);
    assert_eq!(voice.state().udp_routes.get(&new_route), Some(&2));
    assert_eq!(voice.state().udp_routes.get(&second_route), Some(&1));
    first.udp.send(&first.crypt.seal(&opus)).await?;
    assert_eq!(second.receive().await?, [0x83, 1, 5, 3, 0xf8, 0xff, 0xfe]);
    sessions.disconnect(first_game, 1);
    first.udp.send(&first.crypt.seal(&opus)).await?;
    assert!(
        timeout(Duration::from_millis(150), second.receive())
            .await
            .is_err()
    );
    drop(first);
    timeout(Duration::from_secs(2), async {
        while voice.state().udp_routes.contains_key(&second_route) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    game.abort();
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "release measurement of game packets passing the voice routes"]
async fn game_packets_skip_voice_players_at_other_addresses() -> Result<()> {
    let sessions = Sessions::new(512);
    let voice = Voice::default();
    let sockets: Arc<[UdpSocket]> = vec![UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?].into();
    let mut connections = Vec::new();
    let mut peers = Vec::new();
    for index in 0..512_u16 {
        let ip = std::net::IpAddr::from([127, 1, (index >> 8) as u8, index as u8]);
        let peer = SocketAddr::new(ip, 30_000);
        let name = format!("Player {index}");
        let id = admit(&sessions, peer, u64::from(index) + 1, &name)?;
        let identity = sessions.voice_snapshot(id, ip, &name).context("snapshot")?;
        let identity = Identity::Player(identity);
        connections.push(
            voice
                .connect(identity, name, ip, false)
                .ok()
                .context("voice")?,
        );
        peers.push(peer);
    }
    let packet = [0x5a; 200];
    let started = std::time::Instant::now();
    for _ in 0..200 {
        for &peer in &peers {
            assert!(!voice.datagram(&sockets, 0, peer, &packet));
        }
    }
    eprintln!("{:?} per packet", started.elapsed() / (200 * 512));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measures game packets while many players talk in one channel, run it with --release"]
async fn voice_relay_profile() -> Result<()> {
    for listeners in [10_u16, 50, 100] {
        let sessions = Sessions::new(listeners);
        let voice = Voice::default();
        let sockets: Arc<[UdpSocket]> =
            vec![UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?].into();
        let mut speakers = Vec::new();
        let mut relays = Vec::new();
        for index in 0..listeners {
            let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let address = udp.local_addr()?;
            let name = format!("Player {index}");
            let id = admit(&sessions, address, u64::from(index) + 1, &name)?;
            let identity = sessions
                .voice_snapshot(id, address.ip(), &name)
                .context("snapshot")?;
            let connection = voice
                .connect(Identity::Player(identity), name, address.ip(), false)
                .ok()
                .context("voice")?;
            let keys = CryptSetup::decode(&connection.welcome[0][6..])?;
            let mut crypt = Crypt::new(
                keys.key.try_into().unwrap(),
                keys.client_nonce.try_into().unwrap(),
                keys.server_nonce.try_into().unwrap(),
            );
            assert!(voice.datagram(&sockets, 0, address, &crypt.seal(&[0x20, 1])));
            speakers.push((address, crypt, udp));
            let Connection {
                lease,
                mut outgoing,
                ..
            } = connection;
            relays.push(tokio::spawn(async move {
                let mut sent = 0_usize;
                while let Ok(Some((packet, _))) =
                    timeout(Duration::from_millis(500), outgoing.recv()).await
                {
                    let relayed =
                        tunneled_audio(&packet).is_some_and(|audio| lease.send_udp(audio));
                    sent += usize::from(relayed);
                }
                sent
            }));
        }
        let mut audio = vec![0x80, 5, 60];
        audio.extend([0x5a; 60]);
        let game = SocketAddr::from((Ipv4Addr::new(127, 9, 9, 9), 30_000));
        let mut waits = Vec::new();
        for _ in 0..10 {
            for (address, crypt, _) in &mut speakers {
                assert!(voice.datagram(&sockets, 0, *address, &crypt.seal(&audio)));
                for _ in 0..8 {
                    let started = std::time::Instant::now();
                    assert!(!voice.datagram(&sockets, 0, game, &[0x5a; 200]));
                    waits.push(started.elapsed().as_nanos());
                }
                tokio::time::sleep(Duration::from_micros(200)).await;
            }
        }
        let mut sent = 0;
        for relay in relays {
            sent += relay.await?;
        }
        waits.sort_unstable();
        println!(
            "VOICE listeners={listeners} sent={sent} mean_ns={} p50_ns={} p99_ns={} worst_ns={}",
            waits.iter().sum::<u128>() / waits.len() as u128,
            waits[waits.len() / 2],
            waits[waits.len() * 99 / 100],
            waits[waits.len() - 1],
        );
    }
    Ok(())
}
