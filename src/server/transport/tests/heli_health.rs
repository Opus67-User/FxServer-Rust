use super::*;

pub(super) async fn connect_aircraft_comparison_peer(
    server: SocketAddr,
    guid: u64,
) -> Result<(Host<StdUdpSocket>, PeerID, bool)> {
    connect_build_comparison_peer(server, guid, 3889).await
}

pub(super) async fn connect_build_comparison_peer(
    server: SocketAddr,
    guid: u64,
    build: u16,
) -> Result<(Host<StdUdpSocket>, PeerID, bool)> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let form = format!(
        "method=initConnect&name=Aircraft+State+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild={build}"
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

#[tokio::test]
#[ignore = "requires an isolated loopback OneSync helicopter health fixture"]
async fn drives_heli_health_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_HELI_HEALTH_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?);
    let (mut client, peer, extended_ids) = connect_aircraft_comparison_peer(address, guid).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let object_id = u16::from_le_bytes(ranges[2..4].try_into().unwrap()) + 1;
    let id_width = if extended_ids { 16 } else { 13 };

    let mut create = vec![
        (id_width, 110),
        (32, rage_hash("buzzard".bytes()).into()),
        (4, 7),
        (16, 0),
        (1, 0),
        (19, 1000),
        (3, 0),
        (32, 0),
        (3, 0),
        (id_width, 1),
        (1, 1),
        (2, 0b10),
        (6, 0),
        (1, 1),
        (id_width, 122),
        (17, 876),
        (17, 765),
        (3, 0b111),
        (17, 654),
        (17, 543),
        (17, 432),
        (11, 255),
        (11, 0x400 | 511),
        (11, 1023),
        (1, 1),
        (7, 0),
    ];
    let mut record = vec![
        (3, 1),
        (16, 14),
        (id_width, object_id.into()),
        (32, 0),
        (4, 4),
    ];
    append_clone_payload(&mut record, &mut create);
    send_transform_test_clones(&mut client, peer, &record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;
    observe_heli_health(&mut client, peer, object_id, "created").await?;

    let mut update = vec![
        (3, 0b010),
        (6, 0),
        (1, 1),
        (id_width, 71),
        (17, 321),
        (17, 210),
        (3, 0),
        (11, 0x400 | 1023),
        (11, 0),
        (11, 341),
        (1, 0),
        (1, 1),
        (5, 0),
        (1, 1),
        (3, 0),
        (1, 1),
        (id_width, 37),
        (32, 0),
        (5, 0b10000),
    ];
    let mut record = vec![(3, 2), (16, 14), (id_width, object_id.into())];
    append_clone_payload(&mut record, &mut update);
    send_transform_test_clones(&mut client, peer, &record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;
    observe_heli_health(&mut client, peer, object_id, "updated").await?;
    Ok(())
}

pub(super) fn append_clone_payload(record: &mut Vec<(usize, u64)>, fields: &mut Vec<(usize, u64)>) {
    let bit_count = fields.iter().map(|(width, _)| *width).sum::<usize>();
    let bytes = bit_count.div_ceil(8);
    record.push((12, bytes as u64));
    record.append(fields);
    record.push((bytes * 8 - bit_count, 0));
}

async fn observe_heli_health(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object_id: u16,
    phase: &str,
) -> Result<()> {
    let name = b"heli_health:probe\0";
    let args = rmp_serde::to_vec(&(object_id, phase))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    client.flush();
    let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
    let (_, body) = read_message(packet.data()).unwrap();
    assert_eq!(
        split_client_event(&body[2..]).unwrap().0,
        b"heli_health:done"
    );
    Ok(())
}
