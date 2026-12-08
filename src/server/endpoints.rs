use std::{io::ErrorKind, net::SocketAddr};

use anyhow::{Context, Result};
use tokio::net::{TcpListener, UdpSocket};

use crate::config::ServerConfig;

const EPHEMERAL_BIND_ATTEMPTS: usize = 512;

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
