use super::*;
use rusty_enet::{MTU_MAX, PacketReceived, Socket, SocketOptions};
use std::{collections::VecDeque, io};

#[derive(Clone, Copy, Default)]
pub(super) struct Profile {
    pub(super) rtt: u64,
    pub(super) rate: u64,
    jitter: u64,
}

impl Profile {
    pub(super) fn for_peer(i: usize) -> Self {
        let (rtt, jitter, mib) = match (i * 37) % 100 {
            0..20 => (24, 2, 32),
            20..60 => (46, 4, 16),
            60..90 => (76, 6, 8),
            _ => (124, 10, 4),
        };
        Self {
            rtt,
            jitter,
            rate: mib * 1024 * 1024,
        }
    }

    pub(super) fn http_delay(self) {
        if self.rtt > 0 {
            thread::sleep(Duration::from_millis(self.rtt));
        }
    }
}

struct Datagram {
    due: Instant,
    address: SocketAddr,
    data: Box<[u8]>,
}

#[derive(Default)]
struct Link {
    pending: VecDeque<Datagram>,
    seed: u64,
    dropped: u64,
}

impl Link {
    fn push(&mut self, profile: Profile, loss: u64, address: SocketAddr, data: &[u8]) {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        if self.seed % 10000 < loss {
            self.dropped += 1;
            return;
        }
        let spread = profile.jitter * 1000;
        let us = profile.rtt * 500 - spread + (self.seed >> 32) % (2 * spread + 1);
        let due = Instant::now() + Duration::from_micros(us);
        self.pending.push_back(Datagram {
            due,
            address,
            data: data.into(),
        });
    }

    fn pop(&mut self) -> Option<Datagram> {
        if self.pending.front()?.due <= Instant::now() {
            self.pending.pop_front()
        } else {
            None
        }
    }
}

pub(super) struct Network {
    udp: UdpSocket,
    profile: Profile,
    up: Link,
    down: Link,
    loss: u64,
}

impl From<UdpSocket> for Network {
    fn from(udp: UdpSocket) -> Self {
        Self {
            udp,
            profile: Profile::default(),
            up: Link::default(),
            down: Link::default(),
            loss: 0,
        }
    }
}

impl Network {
    pub(super) fn configure(&mut self, i: usize) {
        self.profile = Profile::for_peer(i);
        self.up.seed = (i as u64 + 1) * 0x9e3779b9;
        self.down.seed = (i as u64 + 1) * 0x85ebca6b;
    }

    pub(super) fn enable_loss(&mut self, basis_points: u64) {
        self.loss = basis_points;
    }

    pub(super) fn dropped(&self) -> u64 {
        self.up.dropped + self.down.dropped
    }

    pub(super) fn advance(&mut self) -> io::Result<()> {
        while let Some(packet) = self.up.pop() {
            Socket::send(&mut self.udp, packet.address, &packet.data)?;
        }
        Ok(())
    }
}

impl Socket for Network {
    type Address = SocketAddr;
    type Error = io::Error;

    fn init(&mut self, options: SocketOptions) -> io::Result<()> {
        self.udp.init(options)
    }

    fn send(&mut self, address: SocketAddr, data: &[u8]) -> io::Result<usize> {
        if self.profile.rtt == 0 {
            return Socket::send(&mut self.udp, address, data);
        }
        self.up.push(self.profile, self.loss, address, data);
        Ok(data.len())
    }

    fn receive(
        &mut self,
        buffer: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(SocketAddr, PacketReceived)>> {
        if self.profile.rtt == 0 {
            return self.udp.receive(buffer);
        }
        while let Some((address, PacketReceived::Complete(n))) = self.udp.receive(buffer)? {
            self.down
                .push(self.profile, self.loss, address, &buffer[..n]);
        }
        Ok(self.down.pop().map(|packet| {
            let n = packet.data.len();
            buffer[..n].copy_from_slice(&packet.data);
            (packet.address, PacketReceived::Complete(n))
        }))
    }
}

#[test]
fn delays_both_directions_before_enet_observes_delivery() -> Result<()> {
    let bind = (Ipv4Addr::LOCALHOST, 0);
    let server = UdpSocket::bind(bind)?;
    server.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut client = Network::from(UdpSocket::bind(bind)?);
    client.udp.set_nonblocking(true)?;
    client.configure(0);
    let addr = server.local_addr()?;
    client.send(addr, b"ping")?;
    let request = client.up.pending.front_mut().unwrap();
    request.due = Instant::now();
    client.advance()?;
    let mut buf = [0; MTU_MAX];
    let (size, source) = server.recv_from(&mut buf)?;
    assert_eq!(&buf[..size], b"ping");
    client.profile.rtt = 60_000;
    server.send_to(b"pong", source)?;
    let start = Instant::now();
    while client.down.pending.is_empty() {
        ensure!(start.elapsed() < Duration::from_secs(2));
        assert!(client.receive(&mut buf)?.is_none());
        thread::yield_now();
    }
    client.down.pending.front_mut().unwrap().due = Instant::now();
    let (peer, PacketReceived::Complete(size)) = client.receive(&mut buf)?.unwrap() else {
        anyhow::bail!("partial response");
    };
    assert_eq!(peer, addr);
    assert_eq!(&buf[..size], b"pong");
    Ok(())
}
