use std::{
    io::{self, ErrorKind},
    net::SocketAddr,
    sync::Arc,
};

use rusty_enet::{Address, MTU_MAX, PacketReceived, Socket};
use tokio::net::UdpSocket;

use crate::server::{discovery::Discovery, sessions::Sessions};

pub(super) const OOB_PREFIX: &[u8] = &[0xff; 4];
const ENET_HEADER_PEER_MASK: u16 = 0x0fff;
const ENET_INITIAL_HEADER: u16 = 0x8fff;
const ENET_CONNECT_COMMAND: u8 = 0x82;
const ENET_CONNECT_LENGTH: usize = 48;
const MAX_RECEIVE_FAILURES: u32 = 1000;

pub(super) struct GameSocket {
    sockets: Arc<[UdpSocket]>,
    next_socket: usize,
    discovery: Discovery,
    sessions: Sessions,
    incoming: Vec<u8>,
    receive_failures: u32,
    pub(super) receive_budget: usize,
}

#[derive(Clone, Copy)]
pub(super) struct EndpointPeer {
    pub(super) remote: SocketAddr,
    pub(super) endpoint: usize,
}

impl Address for EndpointPeer {
    fn same_host(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.remote.same_host(&other.remote)
    }

    fn same(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.remote == other.remote
    }

    fn is_broadcast(&self) -> bool {
        self.remote.is_broadcast()
    }
}

impl GameSocket {
    pub(super) fn new(sockets: Arc<[UdpSocket]>, discovery: Discovery, sessions: Sessions) -> Self {
        Self {
            sockets,
            next_socket: 0,
            discovery,
            sessions,
            incoming: vec![0; 65_536],
            receive_failures: 0,
            receive_budget: 0,
        }
    }

    pub(super) fn send_datagram(&self, address: EndpointPeer, packet: &[u8]) -> usize {
        self.sockets[address.endpoint]
            .try_send_to(packet, address.remote)
            .unwrap_or(0)
    }

    fn send_out_of_band(&self, remote: SocketAddr, packet: &[u8]) {
        for socket in self.sockets.iter() {
            let _ = socket.try_send_to(packet, remote);
        }
    }

    fn receive_datagram(&mut self) -> io::Result<Option<(usize, EndpointPeer)>> {
        for _ in 0..self.sockets.len() {
            let endpoint = self.next_socket;
            self.next_socket = (self.next_socket + 1) % self.sockets.len();
            match self.sockets[endpoint].try_recv_from(&mut self.incoming) {
                Ok((length, remote)) => {
                    self.receive_failures = 0;
                    return Ok(Some((length, EndpointPeer { remote, endpoint })));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::ConnectionReset
                    ) => {}
                Err(error) => self.count_receive_failure(error)?,
            }
        }
        Ok(None)
    }

    fn count_receive_failure(&mut self, error: io::Error) -> io::Result<()> {
        self.receive_failures += 1;
        if self.receive_failures > MAX_RECEIVE_FAILURES {
            return Err(error);
        }
        if self.receive_failures == 1 {
            crate::console::error!("Could not receive a game packet, trying again: {error}");
        }
        Ok(())
    }
}

impl Socket for GameSocket {
    type Address = EndpointPeer;
    type Error = io::Error;

    fn send(&mut self, address: EndpointPeer, buffer: &[u8]) -> io::Result<usize> {
        Ok(self.send_datagram(address, buffer))
    }

    fn receive(
        &mut self,
        buffer: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(EndpointPeer, PacketReceived)>> {
        while self.receive_budget != 0 {
            self.receive_budget -= 1;
            let Some((len, peer)) = self.receive_datagram()? else {
                return Ok(None);
            };
            let packet = &self.incoming[..len];
            if let Some(voice) = self.sessions.voice()
                && voice.datagram(&self.sockets, peer.endpoint, peer.remote, packet)
            {
                continue;
            }
            if packet.starts_with(OOB_PREFIX) {
                if let Some(response) = self.discovery.response(packet, peer.remote.ip()) {
                    self.send_out_of_band(peer.remote, &response);
                } else {
                    self.discovery
                        .handle_rcon(packet, peer.remote, &self.sockets);
                }
                continue;
            }
            let Some(header) = packet.get(..2).and_then(|header| header.try_into().ok()) else {
                continue;
            };
            let header = u16::from_be_bytes(header);
            if len > MTU_MAX
                || (header & ENET_HEADER_PEER_MASK == ENET_HEADER_PEER_MASK
                    && !initial_connect_hash(header, packet)
                        .is_some_and(|hash| self.sessions.allows_token_hash(hash, peer.remote)))
            {
                continue;
            }
            buffer[..len].copy_from_slice(packet);
            return Ok(Some((peer, PacketReceived::Complete(len))));
        }
        Ok(None)
    }
}

fn initial_connect_hash(header: u16, packet: &[u8]) -> Option<u32> {
    if header != ENET_INITIAL_HEADER {
        return None;
    }
    let (kind, body) = packet.get(4..)?.split_first()?;
    if *kind != ENET_CONNECT_COMMAND || body.len() + 1 != ENET_CONNECT_LENGTH {
        return None;
    }
    let token = body.last_chunk::<4>()?;
    Some(u32::from_be_bytes(*token))
}

#[cfg(test)]
mod tests;
