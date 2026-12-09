use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type BitField = (usize, u64);

async fn connect_wanted_peer(server: SocketAddr) -> Result<(Host<StdUdpSocket>, PeerID, usize)> {
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Player+Wanted+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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
        .position(|bytes| bytes == b"\r\n\r\n")
        .context("missing initConnect response body")?;
    let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
    let token = session["token"]
        .as_str()
        .with_context(|| format!("missing local session token: {}", session["error"]))?;
    let (mut client, peer) = connect_client(server, token, guid).await;
    next_kind(&mut client, HANDSHAKE).await;
    let width = if session["onesync_lh"].as_bool().unwrap_or_default() {
        16
    } else {
        13
    };
    Ok((client, peer, width))
}

async fn send_clone_tree(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    object: u16,
    create_type: Option<u8>,
    mut tree: Vec<BitField>,
) -> Result<()> {
    let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
    let bytes = bits.div_ceil(8);
    let mut fields = vec![
        (3, if create_type.is_some() { 1 } else { 2 }),
        (16, 14),
        (width, object.into()),
    ];
    if let Some(net_type) = create_type {
        fields.extend([(32, 0), (4, net_type.into())]);
    }
    fields.push((12, bytes as u64));
    fields.append(&mut tree);
    fields.push((bytes * 8 - bits, 0));
    send_transform_test_clones(client, peer, &fields);
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}

fn wanted_update(width: usize, wanted: &[BitField]) -> Vec<BitField> {
    let len = wanted.iter().map(|(width, _)| width).sum::<usize>();
    let mut tree = vec![(3, 0b001), (6, 0), (1, 1), (width, len as u64)];
    tree.extend_from_slice(wanted);
    tree
}

async fn query_wanted(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    stage: &str,
) -> Result<Vec<String>> {
    let name = b"player_wanted:query\0";
    let args = rmp_serde::to_vec(&(stage,))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    client.flush();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).context("probe event")?;
            let receipt = b"player_wanted:receipt\0";
            if body.get(4..4 + receipt.len()) == Some(receipt) {
                let (phase, rows): (String, Vec<String>) =
                    rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                ensure!(phase == stage, "unexpected wanted phase {phase}");
                ensure!(rows.len() == 11, "unexpected number of rows for {stage}");
                return Ok(rows);
            }
        }
    })
    .await?
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust player wanted-state fixture"]
async fn drives_player_wanted_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_PLAYER_WANTED_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_wanted_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let mut rows = query_wanted(&mut client, peer, "missing").await?;
    rows.extend(query_wanted(&mut client, peer, "preclone").await?);
    send_clone_tree(
        &mut client,
        peer,
        width,
        player,
        Some(11),
        vec![(width, 5), (5, 0b11001), (14, 0)],
    )
    .await?;
    rows.extend(query_wanted(&mut client, peer, "created").await?);
    let active = [
        (3, 4),
        (3, 0),
        (3, 2),
        (3, 1),
        (19, 0x7fff),
        (19, 0x42aaa),
        (19, 0x346ab),
        (57, 0),
        (32, 5000),
        (32, 2125),
        (3, 0b111),
    ];
    let inactive = [(3, 0), (3, 0), (3, 1), (3, 0), (3, 0)];
    let repeat = [
        (3, 5),
        (3, 0),
        (3, 3),
        (3, 1),
        (19, 0x42000),
        (19, 0x7fff),
        (19, 0x31000),
        (57, 0),
        (32, 120),
        (32, 0),
        (3, 0),
    ];
    let inactive_evading = [(3, 0), (3, 0), (3, 1), (3, 0), (3, 1)];
    let wrap = [
        (3, 4),
        (3, 0),
        (3, 0),
        (3, 1),
        (19, 0),
        (19, 0x7fff),
        (19, 0x31000),
        (57, 0),
        (32, 0x100),
        (32, 0xffff_ff00),
        (3, 0b001),
    ];
    for (stage, state) in [
        ("active", active.as_slice()),
        ("inactive", inactive.as_slice()),
        ("inactive-again", inactive.as_slice()),
        ("inactive-evading", inactive_evading.as_slice()),
        ("repeat", repeat.as_slice()),
        ("wrap", wrap.as_slice()),
    ] {
        send_clone_tree(
            &mut client,
            peer,
            width,
            player,
            None,
            wanted_update(width, state),
        )
        .await?;
        rows.extend(query_wanted(&mut client, peer, stage).await?);
    }
    let stock = include_str!("../../../../tests/fixtures/player-wanted-queries/expected.log");
    assert_eq!(rows, stock.lines().collect::<Vec<_>>());
    Ok(())
}
