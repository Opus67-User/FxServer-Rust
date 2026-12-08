use super::{
    ped_script_task::{connect_ped_task_peer, send_clone_tree},
    *,
};
use anyhow::{Context, ensure};

type BitField = (usize, u64);

const STOCK_CAPTURE: &str =
    include_str!("../../../../tests/fixtures/entity-attachment-query/stock.log");

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust entity attachment fixture"]
async fn drives_entity_attachment_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_ENTITY_ATTACHMENT_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_ped_task_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let npc = player + 1;
    let car = npc + 1;
    let object = car + 1;
    let missing = object + 19;

    report(&mut client, peer, "zero", 0, 0).await?;
    let entities = [
        (
            player,
            11,
            "player",
            vec![(width, 5), (5, 0b11001), (14, 0)],
        ),
        (
            npc,
            6,
            "npc",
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
        ),
        (
            car,
            0,
            "car",
            vec![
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
        ),
        (
            object,
            5,
            "object",
            vec![
                (width, 44),
                (5, 4),
                (32, rage_hash("prop_barrel_02a".bytes()).into()),
                (7, 0),
                (2, 0),
            ],
        ),
    ];
    for (id, kind, name, create) in entities {
        send_clone_tree(&mut client, peer, width, id, Some(kind), create).await?;
        tokio::time::sleep(Duration::from_millis(150)).await;
        report(&mut client, peer, &format!("{name}-created"), id, 0).await?;
    }

    for (id, kind, name, target) in [
        (player, 11, "player", car),
        (npc, 6, "npc", object),
        (car, 0, "car", object),
        (object, 5, "object", player),
    ] {
        for (stage, state, expected) in [
            ("attached", Attachment::Attached(target), target),
            ("omitted", Attachment::Omitted, target),
            ("missing", Attachment::Attached(missing), 0),
            ("detached", Attachment::Detached, 0),
        ] {
            send_clone_tree(
                &mut client,
                peer,
                width,
                id,
                None,
                attachment_tree(width, kind, state),
            )
            .await?;
            tokio::time::sleep(Duration::from_millis(150)).await;
            report(&mut client, peer, &format!("{name}-{stage}"), id, expected).await?;
        }
    }
    Ok(())
}

enum Attachment {
    Attached(u16),
    Omitted,
    Detached,
}

fn attachment_tree(width: usize, kind: u8, state: Attachment) -> Vec<BitField> {
    let (prefix, trailing) = match kind {
        11 => (0b1101, 9),
        6 => (0b1101, 5 + width),
        0 => (0b0101, 6),
        _ => (0b0101, 2),
    };
    let node = match state {
        Attachment::Attached(target) => vec![
            (1, 1),
            (width, target.into()),
            (if matches!(kind, 6 | 11) { 29 } else { 35 }, 0),
        ],
        Attachment::Detached => vec![(1, 0)],
        Attachment::Omitted => return vec![(if kind == 6 { 3 + width } else { 3 }, 0)],
    };
    let node_length = node.iter().map(|(bits, _)| *bits as u64).sum();
    let mut fields = vec![(4, prefix), (width, node_length)];
    fields.extend(node);
    fields.push((trailing, 0));
    fields
}

async fn report(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    phase: &str,
    object: u16,
    expected: u16,
) -> Result<()> {
    let name = b"entity_attachment:query\0";
    let args = rmp_serde::to_vec(&(phase, object, expected))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    client.flush();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).context("probe event")?;
            let receipt = b"entity_attachment:receipt\0";
            if body.get(4..4 + receipt.len()) == Some(receipt) {
                let (stage, result): (String, String) =
                    rmp_serde::from_slice(&body[4 + receipt.len()..])?;
                ensure!(stage == phase);
                let prefix = format!("ENTITY-ATTACHMENT|{phase}|");
                let expected = STOCK_CAPTURE
                    .lines()
                    .find(|row| row.starts_with(&prefix))
                    .context("missing stock phase")?;
                assert_eq!(result, expected);
                return Ok(());
            }
        }
    })
    .await?
}
