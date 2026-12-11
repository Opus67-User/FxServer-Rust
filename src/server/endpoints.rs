use std::{
    collections::HashSet,
    io::{self, ErrorKind},
    net::{IpAddr, SocketAddr},
    sync::{Arc, RwLock},
};

use anyhow::{Context, Result};
use axum::serve::Listener;
use tokio::net::{TcpListener, TcpStream, UdpSocket};

use crate::config::{ServerConfig, SharedStartupState, StartupState};

const EPHEMERAL_BIND_ATTEMPTS: usize = 512;

#[derive(Clone, Default)]
pub(super) struct PeerBlocks(Arc<RwLock<HashSet<IpAddr>>>);

impl PeerBlocks {
    pub(super) fn block(&self, peer: IpAddr) {
        if !matches!(peer, IpAddr::V4(address) if address.is_loopback()) {
            self.0.write().unwrap().insert(peer);
        }
    }

    pub(super) fn listener(&self, tcp: TcpListener, startup: SharedStartupState) -> FilteredTcp {
        FilteredTcp {
            tcp,
            startup,
            blocks: self.clone(),
        }
    }

    fn rejects(&self, peer: IpAddr, startup: &SharedStartupState) -> bool {
        self.0.read().unwrap().contains(&peer) && !StartupState::read(startup).is_status_proxy(peer)
    }
}

pub(super) struct FilteredTcp {
    tcp: TcpListener,
    startup: SharedStartupState,
    blocks: PeerBlocks,
}

impl Listener for FilteredTcp {
    type Io = TcpStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, peer) = Listener::accept(&mut self.tcp).await;
            if !self.blocks.rejects(peer.ip(), &self.startup) {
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
                .with_context(|| format!("could not bind HTTP listener to {}", config.bind))?;
            let address = tcp
                .local_addr()
                .context("could not read listener address")?;
            let udp = UdpSocket::bind(address)
                .await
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
