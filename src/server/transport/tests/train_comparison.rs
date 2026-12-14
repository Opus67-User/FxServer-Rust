use super::*;

fn train_clone_payload(width: usize, creating: bool, state: &[(usize, u64)]) -> Vec<u8> {
    let mut fields = Vec::new();
    if creating {
        let model = rage_hash(b"freight".iter().copied());
        fields.extend([
            (width, 110),
            (32, u64::from(model)),
            (4, 7),
            (16, 5),
            (1, 0),
            (19, 1000),
            (3, 2),
            (32, 7),
            (3, 0),
        ]);
    } else {
        fields.push((1, 0));
    }
    if state.is_empty() {
        fields.push((1, 0));
    } else {
        let length = state.iter().map(|(width, _)| width).sum::<usize>();
        fields.extend([(3, 0b111), (4, 0), (1, 1), (width, length as u64)]);
        fields.extend_from_slice(state);
        fields.push((6, 0));
    }
    fields.push((if creating { 7 } else { 1 }, 0));
    encode_train_bits(&fields)
}

fn encode_train_bits(fields: &[(usize, u64)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut offset = 0_usize;
    for &(width, value) in fields {
        assert!(width <= 64);
        for shift in (0..width).rev() {
            if offset.is_multiple_of(8) {
                bytes.push(0);
            }
            bytes[offset / 8] |= (((value >> shift) & 1) as u8) << (7 - offset % 8);
            offset += 1;
        }
    }
    bytes
}

async fn send_train_clone(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    object_id: u16,
    creating: bool,
    state: &[(usize, u64)],
) -> Result<()> {
    let tree = train_clone_payload(width, creating, state);
    let mut fields = vec![(3, 5), (32, if creating { 7 } else { 14 })];
    fields.extend([
        (3, if creating { 1 } else { 2 }),
        (16, 14),
        (width, u64::from(object_id)),
    ]);
    if creating {
        fields.extend([(32, 0), (4, 13)]);
    }
    fields.push((12, tree.len() as u64));
    fields.extend(tree.into_iter().map(|byte| (8, u64::from(byte))));
    let wire = crate::server::onesync::encode_test_clone_bits(&fields);
    let size = u16::try_from(wire.len())?.to_le_bytes();
    client.peer_mut(peer).send(
        DATA_CHANNEL,
        &message("msgRoute", &[&u16::MAX.to_le_bytes(), &size, &wire]),
    )?;
    client.flush();
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}

async fn query_train_clone(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    phase: &str,
    object_id: u16,
) -> Result<()> {
    let name = b"train_state:probe\0";
    let payload = rmp_serde::to_vec(&(phase, object_id))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &payload],
        ),
    )?;
    client.flush();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).unwrap();
            let event = b"train_state:recorded\0";
            if body.get(4..4 + event.len()) == Some(event) {
                let (recorded,): (String,) = rmp_serde::from_slice(&body[4 + event.len()..])?;
                anyhow::ensure!(recorded == phase, "unexpected train probe phase {recorded}");
                return Ok(());
            }
        }
    })
    .await?
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust train state fixture"]
async fn drives_train_state_comparison_peer() -> Result<()> {
    drive_train_comparison(false).await
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust train deletion fixture"]
async fn drives_train_deletion_comparison_peer() -> Result<()> {
    drive_train_comparison(true).await
}

async fn drive_train_comparison(deletion: bool) -> Result<()> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let server: SocketAddr = std::env::var("FX_TRAIN_STATE_ADDRESS")?.parse()?;
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Train+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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
        .context("missing HTTP response body")?;
    let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
    let token = session["token"].as_str().context("missing local token")?;
    let width = if session["onesync_lh"].as_bool().unwrap_or_default() {
        16
    } else {
        13
    };
    let (mut client, peer) = connect_client(server, token, guid).await;
    next_kind(&mut client, HANDSHAKE).await;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).context("object ID grant")?;
    let engine = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
    let caboose = engine + 1;
    let blank = engine + 2;
    let common = [
        (width, u64::from(engine)),
        (width, u64::from(caboose)),
        (width, u64::from(engine)),
        (32, 0),
        (8, 41),
    ];
    let train_state = |index, track, speed, state, flags| {
        let mut fields = common.to_vec();
        fields.extend([
            (8, index),
            (8, track),
            (8, 102),
            (8, speed),
            (3, state),
            (11, flags),
        ]);
        fields
    };

    send_train_clone(
        &mut client,
        peer,
        width,
        engine,
        true,
        &train_state(0, 3, 127, 3, 0b10001000100),
    )
    .await?;
    send_train_clone(
        &mut client,
        peer,
        width,
        caboose,
        true,
        &train_state(7, 3, 0xaf, 5, 0b00100000100),
    )
    .await?;
    send_train_clone(&mut client, peer, width, blank, true, &[]).await?;
    query_train_clone(&mut client, peer, "engine", engine).await?;
    query_train_clone(&mut client, peer, "caboose", caboose).await?;
    query_train_clone(&mut client, peer, "blank", blank).await?;
    send_train_clone(
        &mut client,
        peer,
        width,
        caboose,
        false,
        &train_state(8, 6, 0xc0, 2, 0b00001000000),
    )
    .await?;
    query_train_clone(&mut client, peer, "updated", caboose).await?;
    if deletion {
        query_train_clone(&mut client, peer, "delete_caboose", caboose).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        query_train_clone(&mut client, peer, "after_caboose", engine).await?;
        query_train_clone(&mut client, peer, "delete_blank", blank).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        query_train_clone(&mut client, peer, "after_blank", blank).await?;
    }
    Ok(())
}
