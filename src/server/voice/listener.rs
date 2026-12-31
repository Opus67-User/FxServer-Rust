use std::{
    io,
    net::SocketAddr,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::server::wait_for_shutdown;
use anyhow::{Context, Result};
use axum::serve::Listener;
use futures_util::{FutureExt, StreamExt, stream::FuturesUnordered};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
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

use super::{
    Connection, Voice,
    access::{DEBUG, INFO},
    protocol::*,
};

const CONNECTION_WORKERS: usize = 3;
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

struct Accepted {
    stream: FilteredStream,
    address: SocketAddr,
    permit: OwnedSemaphorePermit,
    wait: Duration,
}

pub(in crate::server) struct MixedListener {
    online: bool,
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
        Self {
            tcp,
            voice,
            tls,
            online: false,
        }
    }

    pub(in crate::server) fn with_online(mut self, online: bool) -> Self {
        self.online = online;
        self
    }

    pub(in crate::server) async fn run(
        mut self,
        app: axum::Router,
        shutdown: watch::Receiver<Option<String>>,
    ) -> io::Result<()> {
        let mut workers = JoinSet::new();
        let mut senders = Vec::with_capacity(CONNECTION_WORKERS);
        for _ in 0..CONNECTION_WORKERS {
            let (sender, receiver) = mpsc::channel(MAX_CONNECTIONS);
            senders.push(sender);
            workers.spawn(serve_connections(
                receiver,
                app.clone(),
                self.tls.clone(),
                self.voice.clone(),
                self.online,
                shutdown.clone(),
            ));
        }
        let handshakes = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let stopping = wait_for_shutdown(shutdown);
        tokio::pin!(stopping);
        for sender in senders.iter().cycle() {
            tokio::select! {
                () = &mut stopping => break,
                Some(result) = workers.join_next() => {
                    result?;
                    return Err(io::Error::other("TCP worker stopped unexpectedly"));
                }
                (permit, (stream, address)) = async {
                    let permit = handshakes.clone().acquire_owned().await.expect("listener owns the semaphore");
                    (permit, self.tcp.accept().await)
                } => {
                    let wait = self.tcp.connection_timeout();
                    let client = Accepted { stream, address, permit, wait };
                    sender.try_send(client).map_err(|_| io::Error::other("TCP worker unavailable"))?;
                }
            }
        }
        drop(senders);
        while let Some(result) = workers.join_next().await {
            result?;
        }
        Ok(())
    }

    #[cfg(test)]
    async fn test_server(self, app: axum::Router) -> io::Result<()> {
        let (_sender, shutdown) = watch::channel(None);
        self.run(app, shutdown).await
    }
}

async fn serve_connections(
    mut receiver: mpsc::Receiver<Accepted>,
    app: axum::Router,
    tls: TlsAcceptor,
    voice: Option<(Sessions, Voice)>,
    online: bool,
    shutdown: watch::Receiver<Option<String>>,
) {
    let mut opening = FuturesUnordered::new();
    let mut ongoing = JoinSet::new();
    let mut service = app.into_make_service_with_connect_info::<SocketAddr>();
    loop {
        tokio::select! {
            Some(client) = receiver.recv() => {
                opening.push(client.first_byte(shutdown.clone()));
            }
            Some(result) = opening.next() => {
                let Some((client, first)) = result else { continue };
                let Ok(app) = service.call(client.address).await;
                if first == 0x16 {
                    if client.address.ip().to_canonical().is_loopback() || online {
                        ongoing.spawn(serve_tls(client, app, tls.clone(), voice.clone(), shutdown.clone()));
                    }
                    continue;
                }
                let Accepted { stream, permit, wait, .. } = client;
                drop(permit);
                let mut http = Box::pin(serve_http(stream, app, false, wait, shutdown.clone()));
                let ready = catch_unwind(AssertUnwindSafe(|| http.as_mut().now_or_never()));
                if let Ok(None) = ready {
                    ongoing.spawn(http);
                }
            }
            Some(_) = ongoing.join_next() => {}
            else => break,
        }
    }
}

impl Accepted {
    async fn first_byte(self, shutdown: watch::Receiver<Option<String>>) -> Option<(Self, u8)> {
        let mut first = [0];
        let read = {
            let peek = self.stream.peek(&mut first);
            tokio::pin!(peek);
            match peek.as_mut().now_or_never() {
                Some(result) => result,
                None => tokio::select! {
                    () = wait_for_shutdown(shutdown) => return None,
                    result = timeout(self.wait, peek) => result.ok()?,
                },
            }
        };
        (read.ok()? == 1).then_some((self, first[0]))
    }
}

async fn serve_tls(
    client: Accepted,
    app: PeerRouter,
    tls: TlsAcceptor,
    voice: Option<(Sessions, Voice)>,
    shutdown: watch::Receiver<Option<String>>,
) {
    let Accepted {
        stream,
        address,
        permit,
        wait,
    } = client;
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
    if protocol.is_none()
        && let Some((sessions, voice)) = voice
    {
        match timeout(Duration::from_millis(150), stream.fill_buf()).await {
            Ok(Ok([])) | Ok(Err(_)) => return,
            Ok(Ok(bytes)) if bytes[0].is_ascii_uppercase() => {}
            _ => {
                drop(permit);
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
    let capture = (!h2).then(Arc::<crate::server::resource_http::header_case::Capture>::default);
    let observer = capture.clone();
    let stream = tokio_util::io::InspectReader::new(stream, move |bytes| {
        if let Some(capture) = &observer {
            capture.observe(bytes);
        }
    });
    let app = tower::ServiceBuilder::new()
        .map_request(move |mut request: axum::http::Request<_>| {
            if let Some(capture) = &capture {
                capture.attach(&mut request);
            }
            request
        })
        .map_result(|result: io::Result<axum::response::Response>| {
            let response = result?;
            if response
                .extensions()
                .get::<crate::metrics::CloseConnection>()
                .is_some()
            {
                Err(io::Error::from(io::ErrorKind::ConnectionAborted))
            } else {
                Ok(response)
            }
        })
        .map_err(|never: std::convert::Infallible| -> io::Error { match never {} })
        .service(app);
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
    let Some(_slot) = voice.open_connection(address.ip()) else {
        return Ok(());
    };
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
    voice.log(DEBUG, || {
        format!(
            "Client version 0x{:x}, release {}, OS version {}",
            version.version, version.release, version.os_version
        )
    });
    let connection = match voice.log_in(&sessions, address, &version, auth) {
        Ok(connection) => connection,
        Err(reject) => {
            voice.log(INFO, || {
                format!("Server reject reason: {} - {address}", reject.reason)
            });
            timeout(IO_TIMEOUT, async {
                send(&mut stream, &encode(REJECT, reject)).await?;
                stream.shutdown().await
            })
            .await??;
            return Ok(());
        }
    };
    let client = connection.lease.describe(address);
    voice.log(INFO, || format!("User authenticated - {client}"));
    let ended = connected(stream, frames, connection).await;
    voice.log(INFO, || match &ended {
        Ok(()) => format!("Connection closed - {client}"),
        Err(error) => format!("Error: {error} - Closing connection - {client}"),
    });
    ended
}

pub(super) fn split_player(username: &str) -> Option<(u16, &str)> {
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
            _ = closing.changed() => {
                let notices = std::iter::from_fn(|| outgoing.try_recv().ok());
                for (packet, _) in notices.filter(|(packet, _)| packet.starts_with(&USER_REMOVE.to_be_bytes())).collect::<Vec<_>>() {
                    timeout(IO_TIMEOUT, send(&mut writer, &packet)).await??;
                }
                break;
            }
            _ = tick.tick() => {
                if last_packet.elapsed() >= READ_TIMEOUT || !lease.active() {
                    break;
                }
            }
            packet = outgoing.recv() => {
                let Some((packet, _)) = packet else { break };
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
                    PERMISSION_QUERY => {
                        let query = PermissionQuery::decode(body.as_slice())?;
                        let response = query.reply(lease.admin());
                        timeout(IO_TIMEOUT, send(&mut writer, &response)).await??;
                    }
                    VOICE_TARGET => lease.voice_target(VoiceTarget::decode(body.as_slice())?),
                    USER_STATE => lease.update(UserState::decode(body.as_slice())?),
                    CHANNEL_STATE => lease.temporary_channel(ChannelState::decode(body.as_slice())?),
                    USER_REMOVE => lease.kick(UserRemove::decode(body.as_slice())?),
                    BAN_LIST => {
                        if let Some(bans) = lease.bans(BanList::decode(body.as_slice())?) {
                            timeout(IO_TIMEOUT, send(&mut writer, &bans)).await??;
                        }
                    }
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
