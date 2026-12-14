use std::{
    io,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::server::wait_for_shutdown;
use anyhow::{Context, Result};
use axum::serve::Listener;
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use prost::Message;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{Semaphore, watch},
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
use tower_service::Service;

use crate::server::{
    Sessions,
    endpoints::{FilteredStream, FilteredTcp},
};

use super::{Connection, Voice, invalid_player, protocol::*};

const MAX_CONNECTIONS: usize = 96;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

pub(in crate::server) fn tls(http2: bool) -> Result<(TlsAcceptor, CertificateDer<'static>)> {
    let mut params =
        rcgen::CertificateParams::new(vec!["localhost".into(), "127.0.0.1".into(), "::1".into()])
            .context("could not configure the local listener certificate")?;
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock predates the Unix epoch")?;
    let now = rcgen::date_time_ymd(1970, 1, 1) + elapsed;
    let day = Duration::from_secs(86_400);
    params.not_before = now - day;
    params.not_after = now + 3650 * day;
    let signing_key =
        rcgen::KeyPair::generate().context("could not generate the listener TLS key")?;
    let cert = params
        .self_signed(&signing_key)
        .context("could not create the local listener certificate")?
        .der()
        .clone();
    let mut config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.clone()],
            PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .context("could not configure listener TLS")?;
    if http2 {
        config.alpn_protocols.push(b"h2".to_vec());
    }
    config.alpn_protocols.push(b"http/1.1".to_vec());
    Ok((TlsAcceptor::from(Arc::new(config)), cert))
}

pub(in crate::server) struct MixedListener {
    tcp: FilteredTcp,
    voice: Option<(Sessions, Voice)>,
    tls: TlsAcceptor,
}

impl MixedListener {
    pub(in crate::server) fn new(
        tcp: FilteredTcp,
        voice: Option<(Sessions, Voice)>,
        tls: TlsAcceptor,
    ) -> Self {
        Self { tcp, voice, tls }
    }

    pub(in crate::server) async fn run(
        mut self,
        app: axum::Router,
        shutdown: watch::Receiver<Option<String>>,
    ) -> io::Result<()> {
        let mut service = app.into_make_service_with_connect_info::<SocketAddr>();
        let mut connections = JoinSet::new();
        let handshakes = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let stopping = wait_for_shutdown(shutdown.clone());
        tokio::pin!(stopping);
        loop {
            tokio::select! {
                () = &mut stopping => break,
                (permit, (stream, address)) = async {
                    let permit = handshakes.clone().acquire_owned().await.expect("listener owns the semaphore");
                    (permit, self.tcp.accept().await)
                } => {
                    let wait = self.tcp.connection_timeout();
                    let tls = self.tls.clone();
                    let voice = self.voice.clone();
                    let shutdown = shutdown.clone();
                    let Ok(app) = service.call(address).await;
                    connections.spawn(async move {
                        let mut first = [0];
                        tokio::select! {
                            () = wait_for_shutdown(shutdown.clone()) => return,
                            result = timeout(wait, stream.peek(&mut first)) => {
                                if !matches!(result, Ok(Ok(1))) { return; }
                            }
                        }
                        if first[0] != 0x16 {
                            drop(permit);
                            serve_http(stream, app, false, wait, shutdown).await;
                            return;
                        }
                        if !address.ip().to_canonical().is_loopback() {
                            return;
                        }
                        let stream = tokio::select! {
                            () = wait_for_shutdown(shutdown.clone()) => return,
                            result = timeout(wait, tls.accept(stream)) => match result {
                                Ok(Ok(stream)) => stream,
                                _ => return,
                            }
                        };
                        let mut stream = BufReader::new(stream);
                        let protocol = stream.get_ref().get_ref().1.alpn_protocol();
                        let h2 = protocol == Some(b"h2");
                        if protocol.is_none() && let Some((sessions, voice)) = voice {
                            match timeout(Duration::from_millis(150), stream.fill_buf()).await {
                                Ok(Ok([])) | Ok(Err(_)) => return,
                                Ok(Ok(bytes)) if bytes[0].is_ascii_uppercase() => {}
                                _ => {
                                    tokio::select! {
                                        () = wait_for_shutdown(shutdown) => {}
                                        _ = serve(stream, address, sessions, voice) => {}
                                    }
                                    return;
                                }
                            }
                        }
                        drop(permit);
                        serve_http(stream, app, h2, wait, shutdown).await;
                    });
                }
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
            }
        }
        while connections.join_next().await.is_some() {}
        Ok(())
    }

    #[cfg(test)]
    async fn test_server(self, app: axum::Router) -> io::Result<()> {
        let (_sender, shutdown) = watch::channel(None);
        self.run(app, shutdown).await
    }
}

type PeerRouter = <axum::extract::connect_info::IntoMakeServiceWithConnectInfo<
    axum::Router,
    SocketAddr,
> as Service<SocketAddr>>::Response;

async fn serve_http(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    app: PeerRouter,
    h2: bool,
    wait: Duration,
    shutdown: watch::Receiver<Option<String>>,
) {
    let builder = Builder::new(TokioExecutor::new());
    let mut builder = if h2 {
        builder.http2_only()
    } else {
        builder.http1_only()
    };
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(wait);
    let connection = builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(app));
    tokio::pin!(connection);
    tokio::select! {
        _ = &mut connection => {}
        () = wait_for_shutdown(shutdown) => {
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        }
    }
}

async fn serve(
    mut stream: BufReader<TlsStream<FilteredStream>>,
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
    mut stream: BufReader<TlsStream<FilteredStream>>,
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
mod tests;
