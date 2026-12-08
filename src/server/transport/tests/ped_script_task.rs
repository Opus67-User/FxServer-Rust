use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type BitField = (usize, u64);

pub(super) async fn connect_ped_task_peer(
    server: SocketAddr,
) -> Result<(Host<StdUdpSocket>, PeerID, usize)> {
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Ped+Script+Task+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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

pub(super) async fn send_clone_tree(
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

fn task_update(width: usize, npc: bool, tasks: &[BitField]) -> Vec<BitField> {
    let mut tree = vec![(3, 0b001), (2, 0), (1, 1)];
    if tasks.is_empty() {
        tree.push((1, 0));
    } else {
        let task_bits = tasks.iter().map(|(width, _)| width).sum::<usize>();
        tree.extend([(1, 1), (width, task_bits as u64)]);
        tree.extend_from_slice(tasks);
    }
    tree.push((if npc { 11 + width } else { 12 }, 0));
    tree
}

async fn query_tasks(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    stage: &str,
    object: u16,
) -> Result<Vec<String>> {
    let name = b"ped_script_task:query\0";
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
            let receipt = b"ped_script_task:receipt\0";
            if body.get(4..4 + receipt.len()) == Some(receipt) {
                let (phase, rows): (String, Vec<String>) =
                    rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                ensure!(phase == stage, "unexpected ped task phase {phase}");
                ensure!(rows.len() == 17, "unexpected number of rows for {stage}");
                return Ok(rows);
            }
        }
    })
    .await?
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped script task fixture"]
async fn drives_ped_script_task_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_PED_SCRIPT_TASK_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_ped_task_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let npc = player + 1;
    let mut rows = query_tasks(&mut client, peer, "zero", 0).await?;
    rows.extend(query_tasks(&mut client, peer, "non-ped", 0).await?);
    send_clone_tree(
        &mut client,
        peer,
        width,
        player,
        Some(11),
        vec![(width, 5), (5, 0b11001), (14, 0)],
    )
    .await?;
    let mut scripted = vec![(1, 1), (32, 0xcafe_1234), (3, 6), (8, 0x85)];
    for task in [105, 311, 612] {
        scripted.extend([(10, task), (12, 0xa53)]);
    }
    let clear = [(9, 0)];
    for (stage, state) in [
        ("player-created", None),
        ("player-scripted", Some(scripted.as_slice())),
        ("player-omitted", Some([].as_slice())),
        ("player-cleared", Some(clear.as_slice())),
    ] {
        if let Some(tasks) = state {
            send_clone_tree(
                &mut client,
                peer,
                width,
                player,
                None,
                task_update(width, false, tasks),
            )
            .await?;
        }
        rows.extend(query_tasks(&mut client, peer, stage, player).await?);
    }
    send_clone_tree(
        &mut client,
        peer,
        width,
        npc,
        Some(6),
        vec![
            (width, 104),
            (2, 0),
            (4, 7),
            (32, rage_hash("a_m_m_business_01".bytes()).into()),
            (16, 7),
            (1, 0),
            (32, 0x87bf_f09a),
            (3, 0b010),
            (13, 200),
            (1, 0),
            (width + 2, 0),
        ],
    )
    .await?;
    for (stage, state) in [
        ("npc-created", None),
        ("npc-scripted", Some(scripted.as_slice())),
        ("npc-cleared", Some(clear.as_slice())),
    ] {
        if let Some(tasks) = state {
            send_clone_tree(
                &mut client,
                peer,
                width,
                npc,
                None,
                task_update(width, true, tasks),
            )
            .await?;
        }
        rows.extend(query_tasks(&mut client, peer, stage, npc).await?);
    }
    println!("{}", rows.join("\n"));
    let expected = include_str!("../../../../tests/fixtures/ped-script-task-queries/expected.log");
    assert_eq!(rows, expected.lines().collect::<Vec<_>>());
    Ok(())
}
