use super::*;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust boat fixture"]
async fn drives_boat_condition_comparison_peer() -> Result<()> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let server: SocketAddr = std::env::var("FX_BOAT_CONDITION_ADDRESS")?.parse()?;
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Boat+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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
    let object_id = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;

    let cases: [(&str, &[(usize, u64)]); 14] = [
        ("blank", &[]),
        ("set", &[(1, 1), (2, 2), (3, 0), (14, 0), (1, 0)]),
        ("clear", &[(1, 0), (2, 3), (3, 0), (14, 17), (1, 0)]),
        ("negative", &[(1, 0), (2, 2), (3, 0), (14, 0x200f), (2, 3)]),
        (
            "high-bit-with-resistance",
            &[(1, 1), (2, 0), (3, 0), (14, 0x2000), (2, 2), (16, 123)],
        ),
        ("high-bit", &[(1, 1), (2, 0), (3, 0), (14, 0x2000), (1, 0)]),
        (
            "zero-with-resistance",
            &[(1, 1), (2, 0), (3, 0), (14, 0), (2, 2), (16, 123)],
        ),
        (
            "both-zero",
            &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0)],
        ),
        (
            "timer-only",
            &[(1, 0), (2, 0), (3, 0), (14, 17), (2, 2), (16, 0)],
        ),
        (
            "resistance-high-bit",
            &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0x8000)],
        ),
        (
            "resistance-lsb",
            &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 1)],
        ),
        (
            "resistance-high-value",
            &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 2), (16, 0x4000)],
        ),
        (
            "no-resistance-value",
            &[(1, 0), (2, 0), (3, 0), (14, 0), (2, 3)],
        ),
        (
            "timer-and-resistance",
            &[(1, 0), (2, 0), (3, 0), (14, 13), (2, 2), (16, 123)],
        ),
    ];
    for (index, (phase, condition)) in cases.into_iter().enumerate() {
        let creating = index == 0;
        let mut clone = vec![(3, 5), (32, (index as u64 + 1) * 7)];
        clone.extend([
            (3, if creating { 1 } else { 2 }),
            (16, 14),
            (width, u64::from(object_id)),
        ]);
        if creating {
            clone.extend([(32, 0), (4, 2)]);
        }
        let mut tree = Vec::new();
        if creating {
            let model = rage_hash(b"dinghy".iter().copied());
            tree.extend([
                (width, 110),
                (32, u64::from(model)),
                (4, 7),
                (16, 5),
                (1, 0),
                (19, 1000),
                (3, 2),
                (32, 7),
                (3, 0),
                (1, 0),
                (7, 0),
            ]);
        } else {
            let condition_length = condition.iter().map(|(width, _)| width).sum::<usize>();
            tree.extend([
                (1, 0),
                (3, 0b111),
                (4, 0),
                (1, 1),
                (width, condition_length as u64),
            ]);
            tree.extend_from_slice(condition);
            tree.push((7, 0));
        }
        let tree_size = tree.iter().map(|(width, _)| width).sum::<usize>();
        let tree_bytes = tree_size.div_ceil(8);
        clone.push((12, tree_bytes as u64));
        clone.extend(tree);
        clone.push((tree_bytes * 8 - tree_size, 0));
        let wire = crate::server::onesync::encode_test_clone_bits(&clone);
        let size = u16::try_from(wire.len())?.to_le_bytes();
        client.peer_mut(peer).send(
            DATA_CHANNEL,
            &message("msgRoute", &[&u16::MAX.to_le_bytes(), &size, &wire]),
        )?;
        client.flush();
        next_kind(&mut client, packet_type("msgPackedAcks")).await;

        let name = b"boat_condition:probe\0";
        let payload = rmp_serde::to_vec(&(phase, object_id))?;
        client.peer_mut(peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &payload],
            ),
        )?;
        client.flush();
        let recorded = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (_, packet) = next_kind(&mut client, packet_type("msgNetEvent")).await;
                let (_, body) = read_message(packet.data()).unwrap();
                let event = b"boat_condition:recorded\0";
                if body.get(4..4 + event.len()) == Some(event) {
                    break rmp_serde::from_slice::<(String,)>(&body[4 + event.len()..]);
                }
            }
        })
        .await??;
        ensure!(
            recorded.0 == phase,
            "unexpected boat probe phase {}",
            recorded.0
        );
    }
    Ok(())
}
