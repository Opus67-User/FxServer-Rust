use super::super::*;
use super::{GAME_CHANNEL, message};
use crate::server::{script_events::EntityRpcOperation, transport::packets::token_hash};
use rusty_enet::{MTU_MAX, PacketReceived};
use std::{io, net::UdpSocket as ClientSocket};

struct Counter {
    socket: ClientSocket,
    received: usize,
}

impl Socket for Counter {
    type Address = SocketAddr;
    type Error = io::Error;

    fn send(&mut self, address: SocketAddr, bytes: &[u8]) -> io::Result<usize> {
        Socket::send(&mut self.socket, address, bytes)
    }

    fn receive(
        &mut self,
        bytes: &mut [u8; MTU_MAX],
    ) -> io::Result<Option<(SocketAddr, PacketReceived)>> {
        let packet = self.socket.receive(bytes)?;
        self.received += usize::from(packet.is_some());
        Ok(packet)
    }
}

fn rpc(handle: i32, index: usize) -> EntityRpc {
    EntityRpc {
        handle,
        resource: 42,
        operation: EntityRpcOperation::Heading(index as f32),
    }
}

async fn measure(batch: bool, count: usize) {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    socket.writable().await.unwrap();
    let sessions = Sessions::new(1);
    let token = sessions.admit(address.ip(), 1, "test".into()).unwrap();
    let mut sync = OneSync::for_test(1);
    let world = sync.create_script_world();
    sync.add_peer(1);
    let (creation, handle, owner) = world.reserve_vehicle([0.; 3]).unwrap();
    let mut game = GameHost::new(
        Arc::from([socket]),
        Discovery::new("Test", "", "", "1".into(), 0),
        sessions,
        Some(sync),
        None,
        None,
        None,
    )
    .unwrap();
    let socket = ClientSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let mut client = Host::new(
        Counter {
            socket,
            received: 0,
        },
        HostSettings {
            peer_limit: 1,
            channel_limit: 2,
            ..Default::default()
        },
    )
    .unwrap();
    client.connect(address, 2, token_hash(&token)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    game.host.socket_mut().receive_budget = usize::MAX;
    let peer = loop {
        assert!(Instant::now() < deadline);
        client.service().unwrap();
        if let Some(rusty_enet::Event::Connect { peer, .. }) = game.host.service().unwrap() {
            break peer.id();
        }
        tokio::task::yield_now().await;
    };
    game.player_peers.insert(owner, peer);
    client.socket_mut().received = 0;
    let mut starts = Vec::with_capacity(count);
    let ready = Arc::new(std::sync::Barrier::new(2));
    let client_ready = ready.clone();
    let receiver = std::thread::spawn(move || {
        let mut arrivals = Vec::with_capacity(count);
        client_ready.wait();
        while arrivals.len() < count {
            assert!(Instant::now() < deadline, "received {}", arrivals.len());
            if let Some(rusty_enet::Event::Receive {
                packet, channel_id, ..
            }) = client.service().unwrap()
            {
                let now = Instant::now();
                assert_eq!(channel_id, GAME_CHANNEL);
                let body = rpc(handle, arrivals.len())
                    .operation
                    .encode(42, creation | 0x8000_0000);
                assert_eq!(packet.data(), message("msgRpcNative", &[&body]).data());
                arrivals.push(now);
            }
        }
        (arrivals, client.socket_mut().received)
    });
    ready.wait();
    for index in 0..count {
        starts.push(Instant::now());
        if batch {
            assert!(game.queue_entity_rpc(rpc(handle, index)));
        } else {
            game.send_entity_rpc(rpc(handle, index));
        }
    }
    if batch {
        game.host.flush();
    }
    let send = starts[0].elapsed();
    while !receiver.is_finished() {
        game.host.service().unwrap();
        tokio::task::yield_now().await;
    }
    let (arrivals, datagrams) = receiver.join().unwrap();
    let elapsed = arrivals[count - 1] - starts[0];
    let mut latency: Vec<_> = arrivals
        .into_iter()
        .zip(starts)
        .map(|(end, start)| end - start)
        .collect();
    latency.sort_unstable();
    eprintln!(
        "batch={batch} count={count} datagrams={datagrams} send={send:?} elapsed={elapsed:?} p95={:?}",
        latency[(95 * count).div_ceil(100) - 1]
    );
}

#[tokio::test]
#[ignore = "release loopback entity RPC flush comparison"]
async fn compare_entity_rpc_flush() {
    for trial in 0..6 {
        for count in [1, 1000] {
            for batch in [trial % 2 == 0, trial % 2 != 0] {
                measure(batch, count).await;
            }
        }
    }
}
