use std::{
    collections::HashMap,
    io::{self, ErrorKind},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use rusty_enet::{EventNoRef, Host, HostSettings, MTU_MAX, Packet, PacketReceived, PeerID, Socket};
use tokio::{
    net::UdpSocket,
    time::{MissedTickBehavior, interval},
};

use super::{discovery::Discovery, sessions::Sessions};
use crate::{SERVER_START, hash::rage_hash};

const GAME_CHANNEL: u8 = 0;
const TIME_CHANNEL: u8 = 1;
const HANDSHAKE: u32 = 1;
const OOB_PREFIX: &[u8] = &[0xff; 4];
const PEER_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_INTERVAL: Duration = Duration::from_secs(1);
const SERVICE_INTERVAL: Duration = Duration::from_millis(20);
const SERVICE_BUDGET: usize = 64;
const ENET_HEADER_PEER_MASK: u16 = 0x0fff;
const ENET_INITIAL_HEADER: u16 = 0x8fff;
const ENET_CONNECT_COMMAND: u8 = 0x82;
const ENET_CONNECT_LENGTH: usize = 48;

pub(super) struct Transport {
    sessions: Sessions,
}

impl Transport {
    pub(super) fn new(sessions: Sessions) -> Self {
        Self { sessions }
    }

    pub(super) async fn run(self, socket: UdpSocket, discovery: Discovery) -> Result<()> {
        let socket = Arc::new(socket);
        let mut game = GameHost::new(Arc::clone(&socket), discovery, self.sessions)?;
        let mut tick = interval(SERVICE_INTERVAL);
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = tick.tick() => game.update_peers(),
                result = socket.readable() => result.context("cannot wait on game UDP socket")?,
            }
            game.service()?;
        }
    }
}

struct GameHost {
    host: Host<GameSocket>,
    peers: HashMap<PeerID, GamePeer>,
    sessions: Sessions,
    host_player: Option<HostPlayer>,
}

struct GamePeer {
    address: SocketAddr,
    token_hash: u32,
    player: Option<Player>,
    last_packet: Instant,
    last_frame: Instant,
}

struct Player {
    id: u16,
    name: String,
}

struct HostPlayer {
    peer: PeerID,
    net_id: u16,
    net_base: u32,
}

impl GameHost {
    fn new(socket: Arc<UdpSocket>, discovery: Discovery, sessions: Sessions) -> Result<Self> {
        let host = Host::new(
            GameSocket {
                socket,
                discovery,
                sessions: sessions.clone(),
                incoming: vec![0; 65_536],
                receive_budget: 0,
            },
            HostSettings {
                peer_limit: 64,
                channel_limit: 2,
                ..HostSettings::default()
            },
        )
        .context("could not initialize ENet game transport")?;
        Ok(Self {
            host,
            peers: HashMap::new(),
            sessions,
            host_player: None,
        })
    }

    fn service(&mut self) -> Result<()> {
        self.host.socket_mut().receive_budget = SERVICE_BUDGET;
        for _ in 0..SERVICE_BUDGET {
            let Some(event) = self.host.service().context("ENet game transport failed")? else {
                break;
            };
            match event.no_ref() {
                EventNoRef::Connect { peer, data } => {
                    let Some(address) = self.host.peer(peer).address() else {
                        continue;
                    };
                    self.peers.insert(
                        peer,
                        GamePeer {
                            address,
                            token_hash: data,
                            player: None,
                            last_packet: Instant::now(),
                            last_frame: Instant::now(),
                        },
                    );
                }
                EventNoRef::Disconnect { peer, .. } => self.remove(peer),
                EventNoRef::Receive {
                    peer,
                    channel_id,
                    packet,
                } => self.receive(peer, channel_id, &packet),
            }
        }
        Ok(())
    }

    fn receive(&mut self, peer: PeerID, channel: u8, packet: &Packet) {
        let Some((kind, body)) = read_message(packet.data()) else {
            return;
        };
        let Some(state) = self.peers.get_mut(&peer) else {
            return;
        };
        let Some(player) = &state.player else {
            if kind == HANDSHAKE && channel == GAME_CHANNEL {
                self.connect(peer, body);
            }
            return;
        };
        if !self.sessions.touch(state.address, player.id) {
            self.disconnect(peer);
            return;
        }
        state.last_packet = Instant::now();
        if kind == packet_type("msgIQuit") {
            self.disconnect(peer);
        } else if kind == packet_type("msgIHost") {
            self.elect_host(peer, body);
        } else if kind == packet_type("msgTimeSyncReq") && body.len() == 8 {
            let time = SERVER_START.elapsed().as_millis() as u32;
            let response = message("msgTimeSync", &[body, &time.to_le_bytes()]);
            let _ = self.host.peer_mut(peer).send(TIME_CHANNEL, &response);
        }
    }

    fn connect(&mut self, peer: PeerID, body: &[u8]) {
        let Some(state) = self.peers.get_mut(&peer) else {
            return;
        };
        let accepted = connect_fields(body)
            .filter(|(_, token)| token_hash(token) == state.token_hash)
            .and_then(|(guid, token)| self.sessions.connect(state.address, &guid, &token));
        let Some((id, name)) = accepted else {
            let mut error = OOB_PREFIX.to_vec();
            error.extend_from_slice(b"error Invalid connection token received.");
            self.host.socket().send_datagram(state.address, &error);
            self.disconnect(peer);
            return;
        };
        let response = connect_ok(id, self.host_player.as_ref());
        state.player = Some(Player { id, name });
        state.last_packet = Instant::now();

        let connection = self.host.peer_mut(peer);
        connection.set_throttle(1000, 32, 0);
        connection.set_timeout(10_000_000, 10_000_000, 30_000);
        if connection.send(GAME_CHANNEL, &response).is_err() {
            self.disconnect(peer);
            return;
        }
        self.send_frame(peer);
        self.announce_join(peer);
    }

    fn send_frame(&mut self, peer: PeerID) {
        let frame = message("msgFrame", &[&[0; 6]]);
        let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &frame);
        if let Some(state) = self.peers.get_mut(&peer) {
            state.last_frame = Instant::now();
        }
    }

    fn announce_join(&mut self, peer: PeerID) {
        let Some(joining) = self
            .peers
            .get(&peer)
            .and_then(|state| state.player.as_ref())
        else {
            return;
        };
        let joining_event = player_joining(joining);
        for (&recipient, state) in &self.peers {
            let Some(player) = &state.player else {
                continue;
            };
            let _ = self
                .host
                .peer_mut(recipient)
                .send(GAME_CHANNEL, &joining_event);
            let player_event = player_joining(player);
            let _ = self.host.peer_mut(peer).send(GAME_CHANNEL, &player_event);
        }
    }

    fn elect_host(&mut self, peer: PeerID, body: &[u8]) {
        if self.host_player.is_some() {
            return;
        }
        let Ok(net_base) = body.try_into().map(u32::from_le_bytes) else {
            return;
        };
        let Some(player) = self
            .peers
            .get(&peer)
            .and_then(|state| state.player.as_ref())
        else {
            return;
        };
        self.host_player = Some(HostPlayer {
            peer,
            net_id: player.id,
            net_base,
        });
        let packet = message(
            "msgIHost",
            &[&player.id.to_le_bytes(), &net_base.to_le_bytes()],
        );
        for (&recipient, state) in &self.peers {
            if state.player.is_some() {
                let _ = self.host.peer_mut(recipient).send(GAME_CHANNEL, &packet);
            }
        }
    }

    fn update_peers(&mut self) {
        let mut expired = Vec::new();
        let mut frames = Vec::new();
        for (&peer, state) in &self.peers {
            if state.last_packet.elapsed() >= PEER_TIMEOUT {
                expired.push(peer);
            } else if state.player.is_some() && state.last_frame.elapsed() >= FRAME_INTERVAL {
                frames.push(peer);
            }
        }
        for peer in expired {
            self.disconnect(peer);
        }
        for peer in frames {
            self.send_frame(peer);
        }
    }

    fn disconnect(&mut self, peer: PeerID) {
        self.host.peer_mut(peer).disconnect_now(0);
        self.remove(peer);
    }

    fn remove(&mut self, peer: PeerID) {
        if let Some(state) = self.peers.remove(&peer)
            && let Some(player) = state.player
        {
            self.sessions.disconnect(state.address, player.id);
        }
        if self
            .host_player
            .as_ref()
            .is_some_and(|host| host.peer == peer)
        {
            self.host_player = None;
        }
    }
}

impl Drop for GameHost {
    fn drop(&mut self) {
        while let Some(&peer) = self.peers.keys().next() {
            self.disconnect(peer);
        }
    }
}

struct GameSocket {
    socket: Arc<UdpSocket>,
    discovery: Discovery,
    sessions: Sessions,
    incoming: Vec<u8>,
    receive_budget: usize,
}

impl GameSocket {
    fn send_datagram(&self, address: SocketAddr, packet: &[u8]) -> usize {
        self.socket.try_send_to(packet, address).unwrap_or(0)
    }
}

impl Socket for GameSocket {
    type Address = SocketAddr;
    type Error = io::Error;

    fn send(&mut self, address: SocketAddr, buffer: &[u8]) -> io::Result<usize> {
        Ok(self.send_datagram(address, buffer))
    }

    fn receive(
        &mut self,
        buffer: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(SocketAddr, PacketReceived)>> {
        while self.receive_budget != 0 {
            self.receive_budget -= 1;
            let (len, peer) = match self.socket.try_recv_from(&mut self.incoming) {
                Ok(datagram) => datagram,
                Err(err) if err.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(err) if err.kind() == ErrorKind::ConnectionReset => continue,
                Err(err) => return Err(err),
            };
            let packet = &self.incoming[..len];
            if packet.starts_with(OOB_PREFIX) {
                if peer.ip().to_canonical().is_loopback()
                    && let Some(response) = self.discovery.response(packet)
                {
                    self.send_datagram(peer, &response);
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
                        .is_some_and(|hash| self.sessions.allows_token_hash(hash, peer)))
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

fn read_message(packet: &[u8]) -> Option<(u32, &[u8])> {
    let (kind, body) = packet.split_at_checked(4)?;
    Some((u32::from_le_bytes(kind.try_into().ok()?), body))
}

fn connect_fields(body: &[u8]) -> Option<(String, String)> {
    if body.len() > 1024 {
        return None;
    }
    let mut guid = None;
    let mut token = None;
    for (field, value) in form_urlencoded::parse(body) {
        match field.as_ref() {
            "guid" if guid.is_none() => guid = Some(value.into_owned()),
            "token" if token.is_none() => token = Some(value.into_owned()),
            "guid" | "token" => return None,
            _ => {}
        }
    }
    Some((guid?, token?))
}

fn token_hash(token: &str) -> u32 {
    rage_hash(token.bytes().map(|byte| byte.to_ascii_lowercase()))
}

fn packet_type(name: &str) -> u32 {
    rage_hash(name.bytes())
}

fn message(name: &str, body: &[&[u8]]) -> Packet {
    let mut data = packet_type(name).to_le_bytes().to_vec();
    for field in body {
        data.extend_from_slice(field);
    }
    Packet::reliable(data)
}

fn connect_ok(id: u16, host: Option<&HostPlayer>) -> Packet {
    let (host_id, host_base) = host
        .map(|host| (i32::from(host.net_id), host.net_base as i32))
        .unwrap_or((-1, -1));
    let mut response = HANDSHAKE.to_le_bytes().to_vec();
    response.extend_from_slice(format!(" {id} {host_id} {host_base} -1 -1").as_bytes());
    Packet::reliable(response)
}

fn player_joining(player: &Player) -> Packet {
    let event = b"onPlayerJoining\0";
    let args = rmp_serde::to_vec(&(player.id, &player.name, u32::MAX))
        .expect("player fields serialize to MessagePack");
    message(
        "msgNetEvent",
        &[
            &u16::MAX.to_le_bytes(),
            &(event.len() as u16).to_le_bytes(),
            event,
            &args,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, UdpSocket as StdUdpSocket};

    async fn next_packet(client: &mut Host<StdUdpSocket>) -> (u8, Packet) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(EventNoRef::Receive {
                    channel_id, packet, ..
                }) = client.service().unwrap().map(rusty_enet::Event::no_ref)
                {
                    return (channel_id, packet);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn admits_an_enet_peer_and_exchanges_legacy_game_packets() {
        let local = Ipv4Addr::LOCALHOST;
        let server = UdpSocket::bind((local, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let sessions = Sessions::default();
        let token = sessions
            .admit(local.into(), 42, "Local".to_owned())
            .unwrap();
        let server_task = tokio::spawn(Transport::new(sessions.clone()).run(
            server,
            Discovery::new("Test", "Test", "Test", "1".into(), 0),
        ));
        let socket = StdUdpSocket::bind((local, 0)).unwrap();
        let mut client = Host::new(
            socket,
            HostSettings {
                channel_limit: 2,
                peer_limit: 1,
                ..HostSettings::default()
            },
        )
        .unwrap();

        let peer = client
            .connect(server_address, 2, token_hash(&token))
            .unwrap()
            .id();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if matches!(
                    client.service().unwrap().map(rusty_enet::Event::no_ref),
                    Some(EventNoRef::Connect { .. })
                ) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        let mut data = HANDSHAKE.to_le_bytes().to_vec();
        data.extend_from_slice(format!("token={token}&guid=42").as_bytes());
        client
            .peer_mut(peer)
            .send(GAME_CHANNEL, &Packet::reliable(data))
            .unwrap();

        let (channel, packet) = next_packet(&mut client).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(packet.data(), b"\x01\0\0\0 1 -1 -1 -1 -1");
        let (channel, packet) = next_packet(&mut client).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(
            read_message(packet.data()),
            Some((packet_type("msgFrame"), &[0; 6][..]))
        );
        let (channel, packet) = next_packet(&mut client).await;
        assert_eq!(channel, GAME_CHANNEL);
        let (kind, body) = read_message(packet.data()).unwrap();
        assert_eq!(kind, packet_type("msgNetEvent"));
        assert_eq!(&body[..4], &[255, 255, 16, 0]);
        assert_eq!(&body[4..20], b"onPlayerJoining\0");
        assert_eq!(
            rmp_serde::from_slice::<(u16, String, u32)>(&body[20..]).unwrap(),
            (1, "Local".into(), u32::MAX)
        );

        client
            .peer_mut(peer)
            .send(
                GAME_CHANNEL,
                &message("msgIHost", &[&123_u32.to_le_bytes()]),
            )
            .unwrap();
        let (channel, packet) = loop {
            let (channel, packet) = next_packet(&mut client).await;
            if read_message(packet.data()).unwrap().0 == packet_type("msgIHost") {
                break (channel, packet);
            }
        };
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(
            read_message(packet.data()).unwrap().1,
            &[1, 0, 123, 0, 0, 0]
        );

        client
            .peer_mut(peer)
            .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while sessions.authorizes_http(local.into(), &token) {
                let _ = client.service().unwrap();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        server_task.abort();
        assert!(server_task.await.unwrap_err().is_cancelled());
    }

    #[test]
    fn rejects_other_initial_commands_and_duplicate_admission_fields() {
        let hash = 0x1234_abcd_u32;
        let mut packet = vec![0; 4 + ENET_CONNECT_LENGTH];
        packet[..2].copy_from_slice(&ENET_INITIAL_HEADER.to_be_bytes());
        packet[4] = ENET_CONNECT_COMMAND;
        let token_start = packet.len() - 4;
        packet[token_start..].copy_from_slice(&hash.to_be_bytes());
        assert_eq!(
            initial_connect_hash(ENET_INITIAL_HEADER, &packet),
            Some(hash)
        );
        assert_eq!(initial_connect_hash(0x0fff, &packet), None);
        packet.push(0);
        assert_eq!(initial_connect_hash(ENET_INITIAL_HEADER, &packet), None);
        assert_eq!(
            connect_fields(b"token=abc&guid=42"),
            Some(("42".into(), "abc".into()))
        );
        assert_eq!(connect_fields(b"token=abc&guid=42&token=def"), None);
    }
}
