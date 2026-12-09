use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type BitField = (usize, u64);

async fn connect_vehicle_damage_peer(
    server: SocketAddr,
) -> Result<(Host<StdUdpSocket>, PeerID, usize)> {
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Vehicle+Damage+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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

async fn send_damage_clone(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    object: u16,
    create: bool,
    state: Option<&[BitField]>,
    timestamp: u64,
) -> Result<()> {
    let mut tree = Vec::new();
    if create {
        tree.extend([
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
        ]);
    } else {
        tree.push((1, 0));
    }
    if let Some(damage) = state {
        let length = damage.iter().map(|(width, _)| width).sum::<usize>();
        tree.extend([(1, 1), (3, 0), (1, 1), (width, length as u64)]);
        tree.extend_from_slice(damage);
        tree.push((3, 0));
    } else {
        tree.push((1, 0));
    }
    tree.push((if create { 7 } else { 1 }, 0));
    let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
    let bytes = bits.div_ceil(8);
    let mut fields = vec![
        (3, 5),
        (32, timestamp),
        (3, if create { 1 } else { 2 }),
        (16, 14),
        (width, object.into()),
    ];
    if create {
        fields.extend([(32, 0), (4, 0)]);
    }
    fields.push((12, bytes as u64));
    fields.extend(tree);
    fields.push((bytes * 8 - bits, 0));
    let wire = super::super::super::onesync::encode_test_clone_bits(&fields);
    let size = u16::try_from(wire.len())?.to_le_bytes();
    client.peer_mut(peer).send(
        DATA_CHANNEL,
        &message("msgRoute", &[&u16::MAX.to_le_bytes(), &size, &wire]),
    )?;
    client.flush();
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}

async fn query_damage(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    stage: &str,
    object: u16,
) -> Result<Vec<String>> {
    let name = b"vehicle_damage:query\0";
    let args = rmp_serde::to_vec(&(stage, object))?;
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
            let receipt = b"vehicle_damage:receipt\0";
            if body.get(4..4 + receipt.len()) == Some(receipt) {
                let (phase, rows): (String, Vec<String>) =
                    rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                ensure!(phase == stage, "unexpected vehicle damage phase {phase}");
                ensure!(rows.len() == 16, "unexpected number of rows for {stage}");
                return Ok(rows);
            }
        }
    })
    .await?
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust vehicle damage fixture"]
async fn drives_vehicle_damage_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_VEHICLE_DAMAGE_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_vehicle_damage_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let object = player + 1;
    let player_tree_bits = width + 5;
    let player_tree_bytes = player_tree_bits.div_ceil(8) + 1;
    send_transform_test_clones(
        &mut client,
        peer,
        &[
            (3, 1),
            (16, 14),
            (width, player.into()),
            (32, 0),
            (4, 11),
            (12, player_tree_bytes as u64),
            (width, 5),
            (5, 0b11001),
            (player_tree_bytes * 8 - player_tree_bits, 0),
        ],
    );
    next_kind(&mut client, packet_type("msgPackedAcks")).await;
    let damage = [
        (1, 1),
        (12, 0xabc),
        (1, 1),
        (48, 0x0102_0304_0506),
        (1, 1),
        (4, 0b1100),
        (1, 1),
        (22, 0x042142),
        (1, 1),
        (8, 0b1001_0001),
        (2, 0),
    ];
    let mut records = query_damage(&mut client, peer, "zero", 0).await?;
    for (stage, create, state, time) in [
        ("created", true, None, 7),
        ("damaged", false, Some(damage.as_slice()), 14),
        ("omitted", false, None, 21),
        ("reset", false, Some([(7, 0)].as_slice()), 28),
    ] {
        send_damage_clone(&mut client, peer, width, object, create, state, time).await?;
        records.extend(query_damage(&mut client, peer, stage, object).await?);
    }
    let log = records.join("\n");
    println!("{log}");
    let expected = include_str!("../../../../tests/fixtures/vehicle-damage-queries/expected.log");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        expected.lines().collect::<Vec<_>>()
    );
    Ok(())
}
