use super::{
    ped_script_task::{connect_ped_task_peer, send_clone_tree},
    *,
};
use anyhow::{Context, ensure};

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped relationship fixture"]
async fn drives_ped_relationship_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_PED_RELATIONSHIP_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_ped_task_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let npc = player + 1;
    report(&mut client, peer, "zero", 0).await?;
    report(&mut client, peer, "non-ped", 0).await?;
    send_clone_tree(
        &mut client,
        peer,
        width,
        player,
        Some(11),
        vec![(width, 5), (5, 0b11001), (14, 0)],
    )
    .await?;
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
    for (phase, object, update) in [
        ("player-created", player, None),
        ("npc-created", npc, None),
        (
            "player-assigned",
            player,
            Some(vec![(32, 0xcafe_1234), (32, 0x3650_312e)]),
        ),
        (
            "npc-assigned",
            npc,
            Some(vec![(32, 0x1234_5678), (32, 0xcafe_1234)]),
        ),
        ("player-omitted", player, Some(Vec::new())),
        ("npc-omitted", npc, Some(Vec::new())),
        (
            "player-cleared",
            player,
            Some(vec![(32, 0), (32, 0xffff_ffff)]),
        ),
        ("npc-cleared", npc, Some(vec![(32, 0), (32, 0x1234_5678)])),
    ] {
        if let Some(update) = update {
            let payload = if update.is_empty() {
                vec![(if object == npc { 3 + width } else { 3 }, 0)]
            } else {
                let mut payload = vec![(3, 0b110), (3, 0), (1, 1), (width, 64)];
                payload.extend(update);
                payload.push((if object == npc { 2 + width } else { 6 }, 0));
                payload
            };
            send_clone_tree(&mut client, peer, width, object, None, payload).await?;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        report(&mut client, peer, phase, object).await?;
    }
    Ok(())
}

async fn report(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    phase: &str,
    object: u16,
) -> Result<()> {
    let name = b"ped_relationship:query\0";
    let args = rmp_serde::to_vec(&(phase, object))?;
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
            let receipt = b"ped_relationship:receipt\0";
            if body.get(4..4 + receipt.len()) == Some(receipt) {
                let phase_name: (String,) = rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                ensure!(phase_name.0 == phase);
                return Ok(());
            }
        }
    })
    .await?
}
