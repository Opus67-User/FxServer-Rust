use super::*;

async fn connect_light_comparison_peer(
    server: SocketAddr,
    guid: u64,
) -> Result<(Host<StdUdpSocket>, PeerID, bool)> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let form = format!(
        "method=initConnect&name=Vehicle+Light+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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
#[ignore = "requires an isolated loopback OneSync vehicle light fixture"]
async fn drives_vehicle_light_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_VEHICLE_LIGHT_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?);
    let (mut client, peer, extended_ids) = connect_light_comparison_peer(address, guid).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let object_id = u16::from_le_bytes(ranges[2..4].try_into().unwrap()) + 1;

    let appearance = [
        (48, 0),
        (2, 0),
        (8, 0),
        (1, 1),
        (5, 0),
        (16, 0x800a),
        (2, 0),
        (2, 0),
        (3, 0),
        (64, 0),
        (1, 0),
        (1, 1),
        (8, 151),
        (8, 5),
        (8, 37),
        (5, 0b11010),
    ];
    let game_state = [
        (7, 26),
        (5, 0b01001),
        (3, 0),
        (1, 0),
        (8, 5),
        (1, 1),
        (4, 1),
        (5, 2),
        (14, 0),
        (7, 0b010_0001),
        (4, 7),
        (4, 3),
        (8, 0),
        (8, 0),
        (3, 0),
        (2, 0b10),
        (22, 0),
        (23, 0),
        (1, 1),
        (8, 0),
        (1, 1),
        (32, u32::MAX.into()),
    ];
    let id_width = if extended_ids { 16 } else { 13 };
    let mut tree = vec![
        (id_width, 110),
        (32, rage_hash("adder".bytes()).into()),
        (4, 7),
        (16, 0),
        (1, 0),
        (19, 1000),
        (3, 0),
        (32, 0),
        (3, 0),
        (id_width, 1),
        (1, 1),
        (3, 0b111),
        (4, 0b0001),
        (
            id_width,
            game_state.iter().map(|(width, _)| *width as u64).sum(),
        ),
    ];
    tree.extend(game_state);
    tree.extend([
        (2, 0b01),
        (
            id_width,
            appearance.iter().map(|(width, _)| *width as u64).sum(),
        ),
    ]);
    tree.extend(appearance);
    tree.push((11, 0));
    let tree_bits = tree.iter().map(|(width, _)| *width).sum::<usize>();
    let tree_bytes = tree_bits.div_ceil(8);
    let mut create = vec![
        (3, 1),
        (16, 14),
        (id_width, object_id.into()),
        (32, 0),
        (4, 0),
        (12, tree_bytes as u64),
    ];
    create.extend(tree);
    create.push((tree_bytes * 8 - tree_bits, 0));
    send_transform_test_clones(&mut client, peer, &create);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;

    let name = b"vehicle_light:probe\0";
    let payload = rmp_serde::to_vec(&(object_id,))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &payload],
        ),
    )?;
    client.flush();
    let (_, packet) = next_kind(&mut client, packet_type("msgNetEvent")).await;
    let (_, body) = read_message(packet.data()).unwrap();
    assert_eq!(
        split_client_event(&body[2..]).unwrap().0,
        b"vehicle_light:done"
    );
    Ok(())
}
