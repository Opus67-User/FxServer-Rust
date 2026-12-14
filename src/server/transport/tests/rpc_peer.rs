use super::*;

pub(super) async fn expect_rpc(
    client: &mut Host<StdUdpSocket>,
    hash: u64,
    resource: u32,
    context: u32,
    fields: &[&[u8]],
) {
    let (channel, packet) = next_kind(client, packet_type("msgRpcNative")).await;
    assert_eq!(channel, GAME_CHANNEL);
    let (_, body) = read_message(packet.data()).unwrap();
    let data = [
        &hash.to_le_bytes()[..],
        &resource.to_le_bytes(),
        &context.to_le_bytes(),
    ];
    let expected = data
        .into_iter()
        .chain(fields.iter().copied())
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(body, expected);
}

pub(super) async fn connect_rpc_comparison_peer(
    server: SocketAddr,
    guid: u64,
) -> Result<(Host<StdUdpSocket>, PeerID, bool)> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let form = format!(
        "method=initConnect&name=RPC+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
    );
    let request = format!(
        "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    );
    let mut connection = tokio::net::TcpStream::connect(server).await?;
    connection.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        connection.read_to_end(&mut response),
    )
    .await??;
    let body = response
        .windows(4)
        .position(|field| field == b"\r\n\r\n")
        .context("invalid initConnect response")?;
    let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
    let token = session["token"]
        .as_str()
        .with_context(|| format!("missing local session token: {}", session["error"]))?;
    let (mut client, peer) = connect_client(server, token, guid).await;
    next_kind(&mut client, HANDSHAKE).await;
    let extended_ids = session["onesync_lh"].as_bool().unwrap_or_default();
    Ok((client, peer, extended_ids))
}

pub(super) struct RpcComparisonPeer {
    pub(super) host: Host<StdUdpSocket>,
    pub(super) peer: PeerID,
    width: usize,
    pub(super) first_object: u16,
}

impl RpcComparisonPeer {
    pub(super) async fn connect(server: SocketAddr, guid: u64) -> Result<Self> {
        let (mut host, peer, extended) = connect_rpc_comparison_peer(server, guid).await?;
        host.peer_mut(peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        host.flush();
        let (_, grant) = next_kind(&mut host, packet_type("msgObjectIds")).await;
        let (_, ranges) = read_message(grant.data()).unwrap();
        Ok(Self {
            host,
            peer,
            width: if extended { 16 } else { 13 },
            first_object: u16::from_le_bytes(ranges[2..4].try_into()?) + 1,
        })
    }

    async fn create(&mut self, object: u16, net_type: u64, tree: &[(usize, u64)]) {
        let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
        let bytes = bits.div_ceil(8);
        let mut fields = vec![
            (3, 5),
            (32, 7),
            (3, 1),
            (16, 14),
            (self.width, object.into()),
            (32, 0),
            (4, net_type),
            (12, bytes as u64),
        ];
        fields.extend_from_slice(tree);
        fields.push((bytes * 8 - bits, 0));
        send_transform_test_clones(&mut self.host, self.peer, &fields);
        next_kind(&mut self.host, packet_type("msgPackedAcks")).await;
    }

    pub(super) async fn create_automobile(&mut self, vehicle: u16) {
        let width = self.width;
        self.create(
            vehicle,
            0,
            &[
                (width, 110),
                (32, rage_hash("adder".bytes()).into()),
                (4, 7),
                (16, 0),
                (1, 0),
                (19, 1000),
                (3, 0),
                (32, 0),
                (3, 0),
                (width, 1),
                (1, 1),
                (8, 0),
            ],
        )
        .await
    }

    pub(super) async fn create_player(&mut self) {
        self.create(
            self.first_object,
            11,
            &[(self.width, 5), (5, 0b11001), (14, 0)],
        )
        .await;
    }
}

pub(super) async fn expect_no_observer_rpc(mut observer: Host<StdUdpSocket>) {
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(&mut observer, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
}
