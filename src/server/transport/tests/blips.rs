use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn connect_blip_peer(server: SocketAddr) -> Result<(Host<StdUdpSocket>, PeerID, usize)> {
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let form = format!(
        "method=initConnect&name=Blip+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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

const COORDINATE: u64 = 0x5a03_9bb0_bca6_04b6;
const RADIUS: u64 = 0x4681_8d79_b1f7_499a;
const AREA: u64 = 0xce5d_0e5e_315d_b238;
const ENTITY: u64 = 0x5cde_92c7_02a8_fce7;
const SPRITE: u64 = 0xdf73_5600_a469_6daf;
const REMOVE: u64 = 0x86a6_5257_0e5f_25dd;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust blip fixture"]
async fn drives_blip_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_BLIP_ADDRESS")?.parse()?;
    let stock = std::env::var("FX_BLIP_STOCK").is_ok_and(|value| value == "1");
    let (mut actor, actor_peer, width) = connect_blip_peer(address).await?;
    let (mut observer, _, _) = connect_blip_peer(address).await?;
    let actor_object = spawn_player(&mut actor, actor_peer, width).await?;
    let name = b"blip_probe:run\0";
    let args = rmp_serde::to_vec(&(actor_object,))?;
    actor.peer_mut(actor_peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    actor.flush();
    let (actor_packets, handles) = collect_rpcs(&mut actor, 12).await?;
    let (observer_packets, _) = collect_rpcs(&mut observer, 12).await?;
    ensure!(
        actor_packets == observer_packets,
        "observer and actor RPCs differed"
    );
    ensure!(actor_packets.len() == 11, "expected 11 broadcast packets");
    let [coordinate, radius, area, entity, source] = handles
        .into_iter()
        .map(|handle| handle - 0x100_0000)
        .collect::<Vec<_>>()
        .try_into()
        .ok()
        .context("expected five Lua blip handles")?;
    let unknown = 424242_u32.wrapping_sub(0x100_0000);
    let expected = [
        rpc(
            COORDINATE,
            coordinate,
            &[
                11.25_f32.to_bits(),
                (-12.5_f32).to_bits(),
                13.75_f32.to_bits(),
            ],
        ),
        rpc(
            RADIUS,
            radius,
            &[-21.25_f32, 22.5, 23.75, 24.0].map(f32::to_bits),
        ),
        rpc(
            AREA,
            area,
            &[31.25_f32, -32.5, 33.75, 34.0, 35.0].map(f32::to_bits),
        ),
        rpc(ENTITY, entity, &[actor_object.into()]),
        rpc(ENTITY, source, &[actor_object.into()]),
        rpc(SPRITE, radius, &[12]),
        rpc(SPRITE, radius, &[43]),
        rpc(SPRITE, coordinate, &[(-7_i32) as u32]),
        rpc(SPRITE, unknown, &[5]),
    ];
    assert_eq!(&actor_packets[..9], &expected);
    for (packet, token) in actor_packets[9..].iter().zip([coordinate, area]) {
        let expected = rpc(REMOVE, token, &[]);
        ensure!(
            packet.len() == expected.len() && packet[..12] == expected[..12],
            "remove header differed"
        );
        ensure!(
            (packet == &expected) != stock,
            "unexpected RemoveBlip token behavior"
        );
    }

    let (mut late, late_peer, _) = connect_blip_peer(address).await?;
    let late_object = issue_player_clone(&mut late, late_peer, width).await?;
    assert_ne!(late_object, actor_object);
    let (mut late_packets, _) = collect_rpcs(&mut late, 9).await?;
    let mut replay = vec![
        vec![expected[1].clone(), expected[6].clone()],
        vec![expected[3].clone()],
        vec![expected[4].clone()],
        vec![expected[8].clone()],
    ];
    if stock {
        replay.extend([
            vec![expected[0].clone(), expected[7].clone()],
            vec![expected[2].clone()],
        ]);
    }
    let mut expected_replay = Vec::new();
    for packets in replay {
        let mut start = 0;
        for packet in &packets {
            let at = late_packets[start..]
                .iter()
                .position(|actual| actual == packet)
                .context("expected packet missing or replayed before its creation")?;
            start += at + 1;
        }
        expected_replay.extend(packets);
    }
    late_packets.sort_unstable();
    expected_replay.sort_unstable();
    assert_eq!(late_packets, expected_replay);
    println!(
        "BLIP-WIRE|width={width}|actor=11|observer=11|late={}|shared-replay=5|pointer-token={stock}",
        late_packets.len()
    );
    Ok(())
}

fn rpc(hash: u64, token: u32, words: &[u32]) -> Vec<u8> {
    let resource = rage_hash(b"blip_probe".iter().copied());
    [
        hash.to_le_bytes().as_slice(),
        &resource.to_le_bytes(),
        &token.to_le_bytes(),
    ]
    .into_iter()
    .flatten()
    .copied()
    .chain(words.iter().flat_map(|word| word.to_le_bytes()))
    .collect()
}

async fn spawn_player(client: &mut Host<StdUdpSocket>, peer: PeerID, width: usize) -> Result<u16> {
    let object = issue_player_clone(client, peer, width).await?;
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(object)
}

async fn issue_player_clone(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
) -> Result<u16> {
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let object = u16::from_le_bytes(range[2..4].try_into()?) + 1;

    let tree_bits = width + 5 + 14;
    let tree_bytes = tree_bits.div_ceil(8);
    send_transform_test_clones(
        client,
        peer,
        &[
            (3, 1),
            (16, 14),
            (width, object.into()),
            (32, 0),
            (4, 11),
            (12, tree_bytes as u64),
            (width, 5),
            (5, 0b11001),
            (14, 0),
            (tree_bytes * 8 - tree_bits, 0),
        ],
    );
    Ok(object)
}

async fn collect_rpcs(
    client: &mut Host<StdUdpSocket>,
    max: usize,
) -> Result<(Vec<Vec<u8>>, Vec<u32>)> {
    let mut packets = Vec::new();
    let mut handles = Vec::new();
    let receive = async {
        while packets.len() < max {
            if let Some(EventNoRef::Receive {
                channel_id, packet, ..
            }) = client.service()?.map(|event| event.no_ref())
                && let Some((kind, body)) = read_message(packet.data())
            {
                if kind == packet_type("msgRpcNative") {
                    assert_eq!(channel_id, GAME_CHANNEL);
                    packets.push(body.to_vec());
                } else if kind == packet_type("msgNetEvent") {
                    let receipt = b"blip_probe:receipt\0";
                    if body.get(4..4 + receipt.len()) == Some(receipt) {
                        let (value,): (Vec<u32>,) =
                            rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                        handles = value;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        Ok::<(), anyhow::Error>(())
    };
    if let Ok(result) = tokio::time::timeout(Duration::from_secs(3), receive).await {
        result?;
    }
    Ok((packets, handles))
}
