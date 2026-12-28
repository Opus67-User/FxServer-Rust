use std::{
    collections::{HashMap, HashSet},
    io::{self, ErrorKind},
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, RwLock},
    task::{Context as TaskContext, Poll},
};

use anyhow::{Context, Result};
use axum::serve::Listener;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream, UdpSocket},
};

use crate::config::{ServerConfig, SharedStartupState, StartupState};

const EPHEMERAL_BIND_ATTEMPTS: usize = 512;

#[derive(Clone, Default)]
pub(super) struct PeerBlocks(Arc<PeerState>);

#[derive(Default)]
struct PeerState {
    blocked: RwLock<HashSet<IpAddr>>,
    active: Mutex<HashMap<IpAddr, usize>>,
}

impl PeerBlocks {
    pub(super) fn block(&self, peer: IpAddr) {
        if !matches!(peer, IpAddr::V4(address) if address.is_loopback()) {
            self.0.blocked.write().unwrap().insert(peer);
        }
    }

    pub(super) fn listener(&self, tcp: TcpListener, startup: SharedStartupState) -> FilteredTcp {
        FilteredTcp {
            tcp,
            startup,
            blocks: self.clone(),
        }
    }

    fn admit(
        &self,
        stream: TcpStream,
        peer: IpAddr,
        startup: &SharedStartupState,
    ) -> Option<FilteredStream> {
        let mut tracking = None;
        if !matches!(peer, IpAddr::V4(address) if address.is_loopback()) {
            let startup = StartupState::read(startup);
            if startup.is_status_proxy(peer) {
                return Some(FilteredStream { stream, tracking });
            }
            if self.0.blocked.read().unwrap().contains(&peer) {
                return None;
            }
            let mut active = self.0.active.lock().unwrap();
            let count = active.get(&peer).copied().unwrap_or_default();
            if count >= startup.tcp_connection_limit() {
                return None;
            }
            active.insert(peer, count + 1);
            tracking = Some((self.clone(), peer));
        }
        Some(FilteredStream { stream, tracking })
    }
}

pub(super) struct FilteredStream {
    stream: TcpStream,
    tracking: Option<(PeerBlocks, IpAddr)>,
}

impl FilteredStream {
    pub(super) async fn peek(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.peek(buffer).await
    }
}

impl Drop for FilteredStream {
    fn drop(&mut self) {
        if let Some((peers, peer)) = &self.tracking {
            let mut active = peers.0.active.lock().unwrap();
            if let std::collections::hash_map::Entry::Occupied(mut count) = active.entry(*peer) {
                if *count.get() == 1 {
                    count.remove();
                } else {
                    *count.get_mut() -= 1;
                }
            }
        }
    }
}

impl AsyncRead for FilteredStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for FilteredStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, buffer)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffers: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(context, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

pub(super) struct FilteredTcp {
    tcp: TcpListener,
    startup: SharedStartupState,
    blocks: PeerBlocks,
}

impl FilteredTcp {
    pub(super) fn connection_timeout(&self) -> std::time::Duration {
        let seconds = StartupState::read(&self.startup)
            .convar(b"sv_tcpconnectiontimeoutseconds")
            .and_then(crate::config::console_decimal)
            .and_then(|seconds| u16::try_from(seconds).ok())
            .filter(|seconds| *seconds != 0)
            .unwrap_or(5);
        std::time::Duration::from_secs(seconds.into())
    }
}

impl Listener for FilteredTcp {
    type Io = FilteredStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, peer) = Listener::accept(&mut self.tcp).await;
            if let Some(stream) = self.blocks.admit(stream, peer.ip(), &self.startup) {
                return (stream, peer);
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}

pub(super) struct Bound {
    pub(super) tcp: Vec<TcpListener>,
    pub(super) udp: Vec<UdpSocket>,
}

impl Bound {
    pub(super) async fn bind(config: &ServerConfig) -> Result<Self> {
        if !config.has_explicit_endpoints() {
            if config.bind.port() == 0 {
                return Self::bind_ephemeral(config.bind).await;
            }
            let tcp = TcpListener::bind(config.bind)
                .await
                .inspect_err(|_| crate::structured_trace::bind_error(config.bind))
                .with_context(|| format!("could not bind HTTP listener to {}", config.bind))?;
            let address = tcp
                .local_addr()
                .context("could not read listener address")?;
            let udp = UdpSocket::bind(address)
                .await
                .inspect_err(|_| crate::structured_trace::bind_error(address))
                .with_context(|| format!("could not bind UDP discovery to {address}"))?;
            return Ok(Self {
                tcp: vec![tcp],
                udp: vec![udp],
            });
        }

        let mut tcp = Vec::with_capacity(config.tcp_endpoints.len());
        let mut udp = Vec::with_capacity(config.udp_endpoints.len());
        let mut tcp_error = None;
        for address in &config.tcp_endpoints {
            match TcpListener::bind(address)
                .await
                .with_context(|| format!("could not bind TCP endpoint {address}"))
            {
                Ok(listener) => tcp.push(listener),
                Err(error) => {
                    eprintln!("{error:#}");
                    tcp_error.get_or_insert(error);
                }
            }
        }
        for address in &config.udp_endpoints {
            udp.push(
                UdpSocket::bind(address)
                    .await
                    .inspect_err(|_| crate::structured_trace::bind_error(*address))
                    .with_context(|| format!("could not bind UDP endpoint {address}"))?,
            );
        }
        if tcp.is_empty()
            && (config.local_game || udp.is_empty())
            && let Some(error) = tcp_error
        {
            return Err(error);
        }
        Ok(Self { tcp, udp })
    }

    async fn bind_ephemeral(bind: SocketAddr) -> Result<Self> {
        let mut attempts_left = EPHEMERAL_BIND_ATTEMPTS;
        loop {
            let udp = UdpSocket::bind(bind)
                .await
                .with_context(|| format!("could not bind UDP discovery to {bind}"))?;
            let address = udp
                .local_addr()
                .context("could not read UDP discovery address")?;
            attempts_left -= 1;
            match TcpListener::bind(address).await {
                Ok(tcp) => {
                    return Ok(Self {
                        tcp: vec![tcp],
                        udp: vec![udp],
                    });
                }
                Err(error)
                    if attempts_left > 0
                        && matches!(
                            error.kind(),
                            ErrorKind::AddrInUse | ErrorKind::PermissionDenied
                        ) =>
                {
                    continue;
                }
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("could not bind HTTP listener to {address}"));
                }
            }
        }
    }
}
