use std::{
    io,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use axum::serve::Listener;
use prost::Message;
use tokio::{
    io::AsyncWriteExt,
    task::JoinSet,
    time::{interval, timeout},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    },
    server::TlsStream,
};

use crate::server::{
    Sessions,
    endpoints::{FilteredStream, FilteredTcp},
};

use super::{Connection, Voice, invalid_player, protocol::*};

const MAX_CONNECTIONS: usize = 96;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

pub(in crate::server) fn tls() -> Result<(TlsAcceptor, CertificateDer<'static>)> {
    let mut params =
        rcgen::CertificateParams::new(vec!["localhost".into(), "127.0.0.1".into(), "::1".into()])
            .context("could not configure the local Mumble certificate")?;
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock predates the Unix epoch")?;
    let now = rcgen::date_time_ymd(1970, 1, 1) + elapsed;
    let day = Duration::from_secs(86_400);
    params.not_before = now - day;
    params.not_after = now + 3650 * day;
    let signing_key =
        rcgen::KeyPair::generate().context("could not generate the Mumble TLS key")?;
    let cert = params
        .self_signed(&signing_key)
        .context("could not create the local Mumble certificate")?
        .der()
        .clone();
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.clone()],
            PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .context("could not configure Mumble TLS")?;
    Ok((TlsAcceptor::from(Arc::new(config)), cert))
}

pub(in crate::server) struct MixedListener {
    tcp: FilteredTcp,
    sessions: Sessions,
    voice: Voice,
    tls: TlsAcceptor,
    tasks: JoinSet<Option<(FilteredStream, SocketAddr)>>,
}

impl MixedListener {
    pub(in crate::server) fn new(
        tcp: FilteredTcp,
        sessions: Sessions,
        voice: Voice,
        tls: TlsAcceptor,
    ) -> Self {
        Self {
            tcp,
            sessions,
            voice,
            tls,
            tasks: JoinSet::new(),
        }
    }
}

impl Listener for MixedListener {
    type Io = FilteredStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            tokio::select! {
                (stream, address) = self.tcp.accept(), if self.tasks.len() < MAX_CONNECTIONS => {
                    let voice = self.voice.clone();
                    let sessions = self.sessions.clone();
                    let tls = self.tls.clone();
                    self.tasks.spawn(async move {
                        let mut first = [0];
                        match timeout(IO_TIMEOUT, stream.peek(&mut first)).await {
                            Ok(Ok(1)) if first[0] == 0x16 => {
                                if address.ip().to_canonical().is_loopback()
                                    && let Ok(Ok(stream)) = timeout(IO_TIMEOUT, tls.accept(stream)).await
                                {
                                    let _ = serve(stream, address, sessions, voice).await;
                                }
                                None
                            }
                            Ok(Ok(1)) => Some((stream, address)),
                            _ => None,
                        }
                    });
                }
                result = self.tasks.join_next(), if !self.tasks.is_empty() => {
                    if let Some(Ok(Some(http))) = result {
                        return http;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}

async fn serve(
    mut stream: TlsStream<FilteredStream>,
    address: SocketAddr,
    sessions: Sessions,
    voice: Voice,
) -> Result<()> {
    let mut frames = Frames::default();
    let exchange = timeout(IO_TIMEOUT, async {
        send(
            &mut stream,
            &encode(
                VERSION,
                Version {
                    version: 0x0001_0204,
                    release: "FxServer-Rust".into(),
                    os_version: String::new(),
                },
            ),
        )
        .await?;
        let (kind, body) = frames.receive(&mut stream).await?;
        anyhow::ensure!(kind == VERSION, "Mumble version must be the first message");
        let version = Version::decode(body.as_slice())?;
        let (kind, body) = frames.receive(&mut stream).await?;
        anyhow::ensure!(
            kind == AUTHENTICATE,
            "Mumble authentication must follow the version"
        );
        let authentication = Authenticate::decode(body.as_slice())?;
        anyhow::Ok((version, authentication))
    })
    .await??;
    let (version, auth) = exchange;
    let registered = if version.release != "CitizenFX Client"
        || version.os_version != "Cfx/Embedded"
        || !auth.opus
    {
        Err(Reject {
            kind: 1,
            reason: "Voice requires the embedded CitizenFX Opus client".into(),
        })
    } else {
        let identity = split_player(&auth.username)
            .and_then(|(player, name)| sessions.voice_snapshot(player, address.ip(), name));
        match identity {
            Some(identity) => voice.connect(identity, auth.username, address.ip()),
            None => Err(invalid_player()),
        }
    };
    let connection = match registered {
        Ok(connection) => connection,
        Err(reject) => {
            timeout(IO_TIMEOUT, async {
                send(&mut stream, &encode(REJECT, reject)).await?;
                stream.shutdown().await
            })
            .await??;
            return Ok(());
        }
    };
    connected(stream, frames, connection).await
}

fn split_player(username: &str) -> Option<(u16, &str)> {
    if username.len() > 208 {
        return None;
    }
    let (id, name) = username.strip_prefix('[')?.split_once("] ")?;
    let id = id.parse::<u16>().ok().filter(|id| *id != 0)?;
    (!name.is_empty() && !name.contains('\0')).then_some((id, name))
}

async fn connected(
    mut stream: TlsStream<FilteredStream>,
    mut frames: Frames,
    connection: Connection,
) -> Result<()> {
    let Connection {
        lease,
        mut outgoing,
        mut closing,
        welcome,
    } = connection;
    timeout(IO_TIMEOUT, async {
        for packet in welcome {
            send(&mut stream, &packet).await?;
        }
        anyhow::Ok(())
    })
    .await??;
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut tick = interval(Duration::from_millis(250));
    let mut last_packet = Instant::now();
    let mut window = last_packet;
    let mut count = 0;
    loop {
        tokio::select! {
            _ = closing.changed() => break,
            _ = tick.tick() => {
                if last_packet.elapsed() >= READ_TIMEOUT || !lease.active() {
                    break;
                }
            }
            packet = outgoing.recv() => {
                let Some(packet) = packet else { break };
                if let Some(audio) = tunneled_audio(&packet)
                    && lease.send_udp(audio)
                {
                    continue;
                }
                timeout(IO_TIMEOUT, send(&mut writer, &packet)).await??;
            }
            frame = frames.receive(&mut reader) => {
                let (kind, body) = frame?;
                last_packet = Instant::now();
                if last_packet.duration_since(window) >= Duration::from_secs(1) {
                    window = last_packet;
                    count = 0;
                }
                count += 1;
                if count > 256 {
                    break;
                }
                match kind {
                    PING => {
                        let ping = Ping::decode(body.as_slice())?;
                        let pong = encode(PING, Ping { timestamp: ping.timestamp, good: Some(lease.received_udp()) });
                        timeout(IO_TIMEOUT, send(&mut writer, &pong)).await??;
                    }
                    VOICE_TARGET => lease.voice_target(VoiceTarget::decode(body.as_slice())?),
                    USER_STATE => lease.update(UserState::decode(body.as_slice())?),
                    CHANNEL_STATE => lease.temporary_channel(ChannelState::decode(body.as_slice())?),
                    AUDIO => lease.audio(&body),
                    CRYPT_SETUP => {
                        let setup = CryptSetup::decode(body.as_slice())?;
                        if let Some(response) = lease.resync(setup) {
                            timeout(IO_TIMEOUT, send(&mut writer, &response)).await??;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod udp;
    use super::*;
    use crate::{
        config::{ServerConfig as GameConfig, StartupState},
        resources::ResourceCatalog,
        scripting::{CommandRequest, ScriptRuntime},
    };
    use axum::{Router, extract::ConnectInfo, routing::get, serve::ListenerExt};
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
        let (acceptor, certificate) = tls()?;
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
        let mixed = MixedListener::new(listener, sessions, voice, acceptor);
        let server = tokio::spawn(async move { axum::serve(mixed, Router::new()).await });
        let result = tokio::task::spawn_blocking(move || {
            std::process::Command::new("python")
                .args(["-B", "tools/mumble_audio.py"])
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

    #[tokio::test]
    async fn multiplexes_http_and_tunnels_voice_for_admitted_players() -> Result<()> {
        let local = Ipv4Addr::LOCALHOST;
        let listener = TcpListener::bind((local, 0)).await?;
        let address = listener.local_addr()?;
        let (acceptor, certificate) = tls()?;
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
        let mixed = MixedListener::new(listener, sessions.clone(), voice, acceptor);
        let server = tokio::spawn(async move {
            let app = Router::new().route(
                "/",
                get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move {
                    assert!(peer.ip().is_loopback());
                    "plain HTTP"
                }),
            );
            axum::serve(
                mixed.tap_io(|_| {}),
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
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
            for (sequence, trailer) in [(5, position.as_slice()), (6, positioned_audio.as_slice())]
            {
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
                ChannelRemove::decode(replacement.next(CHANNEL_REMOVE).await?.as_slice())?
                    .channel_id,
                2
            );
            anyhow::Ok(())
        };
        tokio::select! {
            result = timeout(Duration::from_secs(10), exercise) => result??,
            _ = scripts.run(&config, commands_rx, output_tx, &mut event_rx, mpsc::channel(1).1, |_| {}) => unreachable!(),
        }
        server.abort();
        Ok(())
    }
}
