mod udp;
use super::*;
use crate::server::voice::access::Identity;
use crate::{
    config::{ServerConfig as GameConfig, StartupState},
    resources::ResourceCatalog,
    scripting::{CommandRequest, ScriptRuntime},
};
use axum::{Router, extract::ConnectInfo, routing::get};
use std::{fs, net::Ipv4Addr};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_rustls::{
    TlsConnector,
    client::TlsStream as ClientStream,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};

struct Client {
    stream: ClientStream<TcpStream>,
    frames: Frames,
}

impl Client {
    async fn connect(
        address: SocketAddr,
        connector: &TlsConnector,
        username: &str,
    ) -> Result<Self> {
        let socket = TcpStream::connect(address).await?;
        let stream = connector
            .connect(ServerName::try_from("localhost")?, socket)
            .await?;
        let mut client = Self {
            stream,
            frames: Frames::default(),
        };
        client
            .write(
                VERSION,
                Version {
                    version: 0x0001_0204,
                    release: "CitizenFX Client".into(),
                    os_version: "Cfx/Embedded".into(),
                },
            )
            .await?;
        client
            .write(
                AUTHENTICATE,
                Authenticate {
                    username: username.into(),
                    opus: true,
                    ..Default::default()
                },
            )
            .await?;
        Ok(client)
    }

    async fn write(&mut self, kind: u16, message: impl Message) -> Result<()> {
        Ok(send(&mut self.stream, &encode(kind, message)).await?)
    }

    async fn audio(&mut self, sequence: u8) -> Result<()> {
        self.audio_with_position(sequence, &[]).await
    }

    async fn audio_with_position(&mut self, sequence: u8, position: &[u8]) -> Result<()> {
        let size = u8::try_from(6 + position.len())?;
        let mut frame = vec![0, 1, 0, 0, 0, size, 0x80, sequence, 3, 0xf8, 0xff, 0xfe];
        frame.extend_from_slice(position);
        Ok(send(&mut self.stream, &frame).await?)
    }

    async fn target(&mut self, targets: Vec<Target>) -> Result<()> {
        self.write(VOICE_TARGET, VoiceTarget { id: 30, targets })
            .await
    }

    async fn targeted_audio(&mut self, id: u8, sequence: u8) -> Result<()> {
        let frame = [0, 1, 0, 0, 0, 6, 0x80 | id, sequence, 3, 0xf8, 0xff, 0xfe];
        Ok(send(&mut self.stream, &frame).await?)
    }

    async fn expect_loopback(&mut self, sequence: u8) -> Result<()> {
        self.targeted_audio(31, sequence).await?;
        let (kind, body) = timeout(
            Duration::from_secs(3),
            self.frames.receive(&mut self.stream),
        )
        .await??;
        assert_eq!(kind, AUDIO);
        assert_eq!(body[2], sequence);
        Ok(())
    }

    async fn next(&mut self, target: u16) -> Result<Vec<u8>> {
        timeout(Duration::from_secs(3), async {
            loop {
                let (kind, body) = self.frames.receive(&mut self.stream).await?;
                if kind == target {
                    return Ok(body);
                }
            }
        })
        .await?
    }

    async fn sync(&mut self) -> Result<u32> {
        let crypt = CryptSetup::decode(self.next(CRYPT_SETUP).await?.as_slice())?;
        assert_eq!(
            (
                crypt.key.len(),
                crypt.client_nonce.len(),
                crypt.server_nonce.len()
            ),
            (16, 16, 16)
        );
        let codec = CodecVersion::decode(self.next(CODEC_VERSION).await?.as_slice())?;
        assert_eq!(codec.opus, Some(true));
        let root = ChannelState::decode(self.next(CHANNEL_STATE).await?.as_slice())?;
        assert_eq!((root.name.as_str(), root.channel_id), ("Root", Some(0)));
        let channel = ChannelState::decode(self.next(CHANNEL_STATE).await?.as_slice())?;
        assert_eq!(
            (channel.name.as_str(), channel.channel_id),
            ("Game Channel 42", Some(1))
        );
        Ok(ServerSync::decode(self.next(SERVER_SYNC).await?.as_slice())?.session)
    }

    async fn join(&mut self, session: u32, channel: u32) -> Result<()> {
        self.write(
            USER_STATE,
            UserState {
                session: Some(session),
                channel_id: Some(channel),
                ..Default::default()
            },
        )
        .await?;
        let state = UserState::decode(self.next(USER_STATE).await?.as_slice())?;
        assert_eq!(
            (state.session, state.channel_id),
            (Some(session), Some(channel))
        );
        Ok(())
    }
}

async fn exercise_user_deltas(
    first: &mut Client,
    first_session: u32,
    second: &mut Client,
    second_session: u32,
) -> Result<()> {
    second
        .write(
            USER_STATE,
            UserState {
                session: Some(first_session),
                self_mute: Some(true),
                ..Default::default()
            },
        )
        .await?;
    for deaf in [true, false] {
        second
            .write(
                USER_STATE,
                UserState {
                    actor: Some(first_session),
                    name: Some("Other player".into()),
                    mute: Some(true),
                    self_deaf: deaf.then_some(true),
                    self_mute: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        for client in [&mut *first, &mut *second] {
            let delta = UserState::decode(client.next(USER_STATE).await?.as_slice())?;
            assert_eq!(
                delta,
                UserState {
                    session: Some(second_session),
                    actor: Some(second_session),
                    self_deaf: Some(deaf),
                    self_mute: Some(deaf),
                    ..Default::default()
                }
            );
        }
    }
    Ok(())
}

async fn exercise_targets(
    first: &mut Client,
    first_session: u32,
    second: &mut Client,
    second_session: u32,
) -> Result<()> {
    let user = Target {
        session: vec![second_session],
        ..Default::default()
    };
    let channel = Target {
        channel_id: Some(1),
        ..Default::default()
    };
    first.targeted_audio(31, 8).await?;
    assert_eq!(
        first.next(AUDIO).await?,
        [0x80, first_session as u8, 8, 3, 0xf8, 0xff, 0xfe]
    );
    first.targeted_audio(30, 9).await?;
    first.target(vec![user.clone()]).await?;
    first.targeted_audio(30, 10).await?;
    assert_eq!(
        second.next(AUDIO).await?,
        [0x83, first_session as u8, 10, 3, 0xf8, 0xff, 0xfe]
    );
    first.target(vec![channel.clone()]).await?;
    first.targeted_audio(30, 11).await?;
    first.targeted_audio(31, 12).await?;
    assert_eq!(first.next(AUDIO).await?[2], 12);
    second
        .write(
            USER_STATE,
            UserState {
                listening_channel_add: vec![1, 1, 999],
                ..Default::default()
            },
        )
        .await?;
    second.next(USER_STATE).await?;
    let listener = UserState::decode(first.next(USER_STATE).await?.as_slice())?;
    assert_eq!(
        listener,
        UserState {
            session: Some(second_session),
            actor: Some(second_session),
            listening_channel_add: vec![1, 1, 999],
            ..Default::default()
        }
    );
    exercise_user_deltas(first, first_session, second, second_session).await?;
    first.targeted_audio(30, 13).await?;
    assert_eq!(second.next(AUDIO).await?[2], 13);
    first.audio(14).await?;
    assert_eq!(second.next(AUDIO).await?[2], 14);
    first.target(vec![user.clone(), channel.clone()]).await?;
    first.targeted_audio(30, 15).await?;
    assert_eq!(second.next(AUDIO).await?[2], 15);
    first.target(vec![]).await?;
    first.targeted_audio(30, 16).await?;
    first.audio(17).await?;
    assert_eq!(second.next(AUDIO).await?[2], 17);
    second
        .write(
            USER_STATE,
            UserState {
                listening_channel_remove: vec![1],
                ..Default::default()
            },
        )
        .await?;
    second.next(USER_STATE).await?;
    let removed = UserState::decode(first.next(USER_STATE).await?.as_slice())?;
    assert_eq!(removed.listening_channel_remove, [1]);
    first.target(vec![channel.clone(), user]).await?;
    first.targeted_audio(30, 22).await?;
    assert_eq!(second.next(AUDIO).await?[2], 22);
    first.target(vec![channel]).await?;
    first.targeted_audio(30, 23).await?;
    first.expect_loopback(24).await?;
    second
        .write(
            USER_STATE,
            UserState {
                channel_id: Some(999),
                listening_channel_add: vec![1],
                ..Default::default()
            },
        )
        .await?;
    second.expect_loopback(25).await?;
    first.targeted_audio(30, 26).await?;
    first.expect_loopback(27).await?;
    second
        .write(
            USER_STATE,
            UserState {
                listening_channel_add: vec![1],
                plugin_context: Some(b"Manual placement".to_vec()),
                ..Default::default()
            },
        )
        .await?;
    second.expect_loopback(29).await?;
    first.expect_loopback(30).await?;
    first.targeted_audio(30, 28).await?;
    assert_eq!(second.next(AUDIO).await?[2], 28);
    Ok(())
}

fn admit(sessions: &Sessions, peer: SocketAddr, guid: u64, name: &str) -> Result<u16> {
    let token = sessions
        .admit(peer.ip(), guid, name.into())
        .map_err(anyhow::Error::msg)?;
    let (id, _) = sessions
        .connect(peer, &guid.to_string(), &token)
        .context("could not admit local player")?;
    Ok(id)
}

#[tokio::test]
#[ignore = "requires Python with PyAV and libopus"]
async fn relays_decodable_mumble_audio_between_tls_clients() -> Result<()> {
    check_opus("tls").await
}

#[tokio::test]
#[ignore = "requires Python with PyAV, libopus and pymumble"]
async fn relays_decodable_mumble_audio_between_udp_clients() -> Result<()> {
    check_opus("udp").await
}

async fn check_opus(mode: &'static str) -> Result<()> {
    use crate::server::{discovery::Discovery, transport::Transport};

    let local = Ipv4Addr::LOCALHOST;
    let listener = TcpListener::bind((local, 0)).await?;
    let port = listener.local_addr()?.port();
    let (acceptor, certificate) = tls(false)?;
    let directory = tempfile::tempdir()?;
    let cert_path = directory.path().join("listener.der");
    fs::write(&cert_path, certificate.as_ref())?;
    let voice = Voice::default();
    let sessions = Sessions::new(2).with_voice(Some(voice.clone()));
    for (id, name) in [(1, "First"), (2, "Second")] {
        let peer = SocketAddr::from((local, 40000 + id));
        assert_eq!(admit(&sessions, peer, u64::from(id), name)?, id);
    }
    let listener = crate::server::endpoints::PeerBlocks::default()
        .listener(listener, StartupState::new(&GameConfig::default()));
    let socket = tokio::net::UdpSocket::bind((local, port)).await?;
    let discovery = Discovery::new("audio", "", "", "2".into(), 1);
    let game = tokio::spawn(Transport::new(sessions.clone()).run(socket, discovery));
    let mixed = MixedListener::new(listener, Some((sessions, voice)), acceptor);
    let server = tokio::spawn(async move { mixed.test_server(Router::new()).await });
    let result = tokio::task::spawn_blocking(move || {
        std::process::Command::new("python")
            .args(["-B", "tools/verification/mumble_audio.py"])
            .arg(port.to_string())
            .arg(cert_path)
            .arg(mode)
            .status()
    })
    .await;
    server.abort();
    game.abort();
    anyhow::ensure!(result??.success(), "Mumble audio check failed");
    Ok(())
}

async fn http_test_listener() -> Result<(MixedListener, SocketAddr)> {
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = tcp.local_addr()?;
    let listener = crate::server::endpoints::PeerBlocks::default()
        .listener(tcp, StartupState::new(&GameConfig::default()));
    let listener = MixedListener::new(listener, None, tls(false)?.0);
    Ok((listener, address))
}

#[tokio::test]
async fn fresh_requests_pass_idle_and_pending_connections_and_shutdown_drains_responses()
-> Result<()> {
    let (listener, address) = http_test_listener().await?;
    let gate = Arc::new(tokio::sync::Barrier::new(CONNECTION_WORKERS + 1));
    let pending = gate.clone();
    let app = Router::new()
        .route(
            "/peer",
            get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.to_string() }),
        )
        .route(
            "/slow",
            get(move || {
                let pending = pending.clone();
                async move {
                    pending.wait().await;
                    pending.wait().await;
                    "finished"
                }
            }),
        );
    let (stop, shutdown) = watch::channel(None);
    let server = tokio::spawn(listener.run(app, shutdown));
    timeout(IO_TIMEOUT, async {
        let _idle = TcpStream::connect(address).await?;
        let mut fragmented = TcpStream::connect(address).await?;
        fragmented.write_all(b"G").await?;
        let mut waiting = Vec::new();
        for _ in 0..CONNECTION_WORKERS {
            let mut socket = TcpStream::connect(address).await?;
            socket
                .write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await?;
            waiting.push(socket);
        }
        gate.wait().await;
        let fresh = TcpStream::connect(address).await?;
        let request = b"GET /peer HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        for (mut socket, remaining) in [(fresh, &request[..]), (fragmented, &request[1..])] {
            let expected = socket.local_addr()?.to_string();
            socket.write_all(remaining).await?;
            let mut reply = String::new();
            socket.read_to_string(&mut reply).await?;
            assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with(&expected));
        }
        stop.send_replace(Some("test".into()));
        gate.wait().await;
        for mut socket in waiting {
            let mut reply = String::new();
            socket.read_to_string(&mut reply).await?;
            assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("finished"));
        }
        server.await??;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn a_panicking_handler_only_closes_its_own_connection() -> Result<()> {
    let (listener, address) = http_test_listener().await?;
    let app = Router::new().fallback(|uri: axum::http::Uri| async move {
        assert_ne!(uri.path(), "/fail", "intentional request failure");
        "healthy"
    });
    let (stop, shutdown) = watch::channel(None);
    let server = tokio::spawn(listener.run(app, shutdown));
    timeout(IO_TIMEOUT, async {
        let mut failing = TcpStream::connect(address).await?;
        failing
            .write_all(b"GET /fail HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        match failing.read(&mut [0]).await {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            other => panic!("expected closed connection, got {other:?}"),
        }
        for _ in 0..CONNECTION_WORKERS {
            let mut socket = TcpStream::connect(address).await?;
            socket
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await?;
            let mut reply = String::new();
            socket.read_to_string(&mut reply).await?;
            assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("healthy"));
        }
        stop.send_replace(Some("test".into()));
        server.await??;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn negotiates_tls_http_versions_with_and_without_voice() -> Result<()> {
    for (http2, with_voice) in [(false, false), (true, false), (true, true)] {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = tcp.local_addr()?;
        let listener = crate::server::endpoints::PeerBlocks::default()
            .listener(tcp, StartupState::new(&GameConfig::default()));
        let (acceptor, certificate) = tls(http2)?;
        let mut roots = RootCertStore::empty();
        roots.add(certificate)?;
        let mut client = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let voice = with_voice.then(|| (Sessions::new(1), Voice::default()));
        let listener = MixedListener::new(listener, voice, acceptor);
        let app = Router::new().route("/", get(|| async { "secure" }));
        let server = tokio::spawn(listener.test_server(app));
        for offered in [
            vec![b"h2".to_vec(), b"http/1.1".to_vec()],
            vec![b"http/1.1".to_vec()],
            Vec::new(),
        ] {
            client.alpn_protocols = offered.clone();
            let connector = TlsConnector::from(Arc::new(client.clone()));
            let mut stream = connector
                .connect(
                    ServerName::try_from("localhost")?,
                    TcpStream::connect(address).await?,
                )
                .await?;
            let protocol = stream.get_ref().1.alpn_protocol();
            if http2 && offered.len() == 2 {
                assert_eq!(protocol, Some(b"h2".as_slice()));
                stream
                    .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
                    .await?;
                let mut frame = [0; 9];
                timeout(IO_TIMEOUT, stream.read_exact(&mut frame)).await??;
                assert_eq!(frame[3], 4);
            } else {
                assert_eq!(
                    protocol,
                    (!offered.is_empty()).then_some(b"http/1.1".as_slice())
                );
                stream
                    .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .await?;
                let mut response = Vec::new();
                timeout(IO_TIMEOUT, stream.read_to_end(&mut response)).await??;
                assert!(response.starts_with(b"HTTP/1.1 200") && response.ends_with(b"secure"));
            }
        }
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn multiplexes_http_and_tunnels_voice_for_admitted_players() -> Result<()> {
    let local = Ipv4Addr::LOCALHOST;
    let listener = TcpListener::bind((local, 0)).await?;
    let address = listener.local_addr()?;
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
    let second_game = SocketAddr::from((local, 40002));
    assert_eq!(admit(&sessions, first_game, 101, "First")?, 1);
    assert_eq!(admit(&sessions, second_game, 102, "Second")?, 2);

    let directory = tempfile::tempdir()?;
    let probe = directory.path().join("voice_probe");
    fs::create_dir(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
MumbleCreateChannel(0)
Citizen.InvokeNative(0x262663C5, 42)
MumbleCreateChannel(42)
RegisterCommand('voice_mute', function(_, args)
    local mute = args[1] == 'yes'
    MumbleSetPlayerMuted(1, mute)
    local result = MumbleIsPlayerMuted(1)
    assert((mute and result == 1) or (not mute and result == false))
end, true)
"#,
    )?;
    let mut config = GameConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("voice_probe".into());
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(directory.path())?,
        &config,
        StartupState::new(&config),
        Some(sessions.clone()),
        None,
        None,
    )?;
    let (commands, commands_rx) = mpsc::channel(2);
    let (output_tx, _output_rx) = mpsc::channel(1);
    let (_event_tx, mut event_rx) = mpsc::channel(1);
    let listener = crate::server::endpoints::PeerBlocks::default()
        .listener(listener, StartupState::new(&config));
    let mixed = MixedListener::new(listener, Some((sessions.clone(), voice)), acceptor);
    let server = tokio::spawn(async move {
        let app = Router::new().route(
            "/",
            get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move {
                assert!(peer.ip().is_loopback());
                "plain HTTP"
            }),
        );
        mixed.test_server(app).await
    });

    let exercise = async {
        let mut http = TcpStream::connect(address).await?;
        http.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        let mut response = Vec::new();
        http.read_to_end(&mut response).await?;
        assert!(response.starts_with(b"HTTP/1.1 200") && response.ends_with(b"plain HTTP"));

        let mut impostor = Client::connect(address, &connector, "[1] Wrong").await?;
        let rejection = Reject::decode(impostor.next(REJECT).await?.as_slice())?;
        assert_eq!(rejection.kind, 2);
        let mut first = Client::connect(address, &connector, "[1] First").await?;
        let first_session = first.sync().await?;
        let mut duplicate = Client::connect(address, &connector, "[1] First").await?;
        assert_eq!(
            Reject::decode(duplicate.next(REJECT).await?.as_slice())?.kind,
            5
        );
        let mut second = Client::connect(address, &connector, "[2] Second").await?;
        let second_session = second.sync().await?;
        assert_ne!(first_session, second_session);
        first.next(USER_STATE).await?;

        first.audio(1).await?;
        assert_eq!(
            second.next(AUDIO).await?,
            [0x83, first_session as u8, 1, 3, 0xf8, 0xff, 0xfe]
        );
        first.audio_with_position(7, &[0; 16]).await?;
        assert_eq!(
            second.next(AUDIO).await?,
            [0x83, first_session as u8, 7, 3, 0xf8, 0xff, 0xfe]
        );
        for client in [&mut first, &mut second] {
            client
                .write(
                    USER_STATE,
                    UserState {
                        plugin_context: Some(b"Manual placement\0".to_vec()),
                        ..Default::default()
                    },
                )
                .await?;
            client.expect_loopback(20).await?;
        }
        first.expect_loopback(21).await?;
        let position = [1.5_f32, 2.5, 3.5].map(f32::to_le_bytes).concat();
        let distance = 15_f32.to_le_bytes();
        let positioned_audio = [position.as_slice(), distance.as_slice()].concat();
        for (sequence, trailer) in [(5, position.as_slice()), (6, positioned_audio.as_slice())] {
            first.audio_with_position(sequence, trailer).await?;
            let expected = [
                &[0x83, first_session as u8, sequence, 3, 0xf8, 0xff, 0xfe],
                trailer,
            ]
            .concat();
            assert_eq!(second.next(AUDIO).await?, expected);
        }
        first.join(first_session, 1).await?;
        second.next(USER_STATE).await?;
        first.audio(2).await?;
        assert!(
            timeout(Duration::from_millis(100), second.next(AUDIO))
                .await
                .is_err()
        );
        exercise_targets(&mut first, first_session, &mut second, second_session).await?;
        second.join(second_session, 1).await?;
        let joined = UserState::decode(first.next(USER_STATE).await?.as_slice())?;
        assert_eq!(joined.listening_channel_remove, [1]);
        assert!(joined.listening_channel_add.is_empty());

        commands
            .send(CommandRequest::Terminal("voice_mute yes".into()))
            .await?;
        let muted = UserState::decode(second.next(USER_STATE).await?.as_slice())?;
        assert_eq!(
            (muted.session, muted.mute),
            (Some(first_session), Some(true))
        );
        first.audio(3).await?;
        assert!(
            timeout(Duration::from_millis(100), second.next(AUDIO))
                .await
                .is_err()
        );
        commands
            .send(CommandRequest::Terminal("voice_mute no".into()))
            .await?;
        let unmuted = UserState::decode(second.next(USER_STATE).await?.as_slice())?;
        assert_eq!(unmuted.mute, Some(false));
        first.audio(4).await?;
        assert_eq!(second.next(AUDIO).await?[2], 4);

        second
            .write(
                PING,
                Ping {
                    timestamp: Some(19),
                    good: None,
                },
            )
            .await?;
        let pong = Ping::decode(second.next(PING).await?.as_slice())?;
        assert_eq!((pong.timestamp, pong.good), (Some(19), Some(0)));

        sessions.disconnect(first_game, 1);
        let removed = UserRemove::decode(second.next(USER_REMOVE).await?.as_slice())?;
        assert_eq!(removed.session, first_session);
        second
            .write(
                USER_STATE,
                UserState {
                    listening_channel_add: vec![0, 0, 999],
                    ..Default::default()
                },
            )
            .await?;
        second.next(USER_STATE).await?;
        assert_eq!(admit(&sessions, first_game, 103, "Replacement")?, 1);
        let mut replacement = Client::connect(address, &connector, "[1] Replacement").await?;
        let snapshot = UserState::decode(replacement.next(USER_STATE).await?.as_slice())?;
        assert_eq!(
            snapshot,
            UserState {
                session: Some(second_session),
                name: Some("[2] Second".into()),
                channel_id: Some(1),
                mute: Some(false),
                self_mute: Some(false),
                self_deaf: Some(false),
                listening_channel_add: vec![0],
                ..Default::default()
            }
        );
        let sync = ServerSync::decode(replacement.next(SERVER_SYNC).await?.as_slice())?;
        assert_ne!(sync.session, first_session);
        second.next(USER_STATE).await?;
        second
            .write(
                CHANNEL_STATE,
                ChannelState {
                    channel_id: None,
                    parent: Some(0),
                    name: "Game Channel 81".into(),
                    temporary: Some(true),
                },
            )
            .await?;
        let channel = ChannelState::decode(replacement.next(CHANNEL_STATE).await?.as_slice())?;
        assert_eq!(
            (channel.name.as_str(), channel.channel_id, channel.temporary),
            ("Game Channel 81", Some(2), Some(true))
        );
        let moved = UserState::decode(second.next(USER_STATE).await?.as_slice())?;
        assert_eq!(
            (moved.session, moved.channel_id),
            (Some(second_session), Some(2))
        );
        sessions.disconnect(second_game, 2);
        assert_eq!(
            UserRemove::decode(replacement.next(USER_REMOVE).await?.as_slice())?.session,
            second_session
        );
        assert_eq!(
            ChannelRemove::decode(replacement.next(CHANNEL_REMOVE).await?.as_slice())?.channel_id,
            2
        );
        anyhow::Ok(())
    };
    tokio::select! {
        result = timeout(Duration::from_secs(10), exercise) => result??,
        _ = scripts.run(commands_rx, output_tx, &mut event_rx, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    server.abort();
    Ok(())
}

#[tokio::test]
async fn the_listener_accepts_requests_while_ninety_six_players_use_voice() -> Result<()> {
    let local = Ipv4Addr::LOCALHOST;
    let tcp = TcpListener::bind((local, 0)).await?;
    let address = tcp.local_addr()?;
    let (acceptor, certificate) = tls(false)?;
    let mut roots = RootCertStore::empty();
    roots.add(certificate)?;
    let connector = TlsConnector::from(Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ));
    let voice = Voice::default();
    let sessions = Sessions::new(128).with_voice(Some(voice.clone()));
    let listener = crate::server::endpoints::PeerBlocks::default()
        .listener(tcp, StartupState::new(&GameConfig::default()));
    let mixed = MixedListener::new(listener, Some((sessions.clone(), voice)), acceptor);
    let app = Router::new().route("/", get(|| async { "alive" }));
    let server = tokio::spawn(mixed.test_server(app));
    let request = async || -> Result<bool> {
        let mut http = TcpStream::connect(address).await?;
        http.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        let mut reply = String::new();
        Ok(
            timeout(Duration::from_secs(8), http.read_to_string(&mut reply))
                .await
                .is_ok_and(|read| read.is_ok())
                && reply.ends_with("alive"),
        )
    };
    let mut clients = Vec::new();
    for index in 1..=96_u16 {
        if index == 96 {
            assert!(request().await?, "HTTP fails with 95 voice players");
        }
        let game = SocketAddr::from((local, 41000 + index));
        let id = admit(&sessions, game, index.into(), "Player")?;
        let mut client = Client::connect(address, &connector, &format!("[{id}] Player")).await?;
        client.next(SERVER_SYNC).await?;
        clients.push(client);
    }
    assert!(request().await?, "HTTP fails with 96 voice players");
    server.abort();
    Ok(())
}

#[test]
fn scripts_can_create_one_voice_channel_per_player() {
    let voice = Voice::default();
    for id in 1..=300 {
        voice.create_channel(id);
    }
    assert_eq!(voice.state().channels.len(), 300);
}

#[test]
fn channel_announcements_do_not_use_the_audio_queue_budget() -> Result<()> {
    let sessions = Sessions::new(1);
    let voice = Voice::default();
    let peer = SocketAddr::from((Ipv4Addr::LOCALHOST, 40001));
    let id = admit(&sessions, peer, 1, "First")?;
    let identity = sessions
        .voice_snapshot(id, peer.ip(), "First")
        .context("snapshot")?;
    let mut connection = voice
        .connect(
            Identity::Player(identity),
            "[1] First".into(),
            peer.ip(),
            false,
        )
        .ok()
        .context("voice")?;
    for channel in 1..=100 {
        voice.create_channel(channel);
    }
    let loopback = |seq| connection.lease.audio(&[0x9f, seq, 3, 0xf8, 0xff, 0xfe]);
    for seq in 0..=96 {
        loopback(seq);
    }
    for _ in 0..100 {
        let (packet, _) = connection.outgoing.try_recv()?;
        assert!(packet.starts_with(&CHANNEL_STATE.to_be_bytes()));
    }
    assert_eq!(connection.outgoing.len(), 96);
    for seq in 0..96 {
        let (packet, _) = connection.outgoing.try_recv()?;
        assert_eq!(tunneled_audio(&packet).unwrap()[2], seq);
    }
    loopback(97);
    let (packet, _) = connection.outgoing.try_recv()?;
    assert_eq!(tunneled_audio(&packet).unwrap()[2], 97);
    Ok(())
}
