use super::{
    ped_script_task::{connect_ped_task_peer, send_clone_tree},
    *,
};
use anyhow::ensure;

const MODEL_PED: &str = "a_m_m_business_01";
const MODEL_OBJECT: &str = "prop_barrel_02a";
const MODEL_VEHICLE: &str = "adder";

#[tokio::test]
#[ignore = "requires an isolated stock or Rust OneSync entity creation fixture"]
async fn drives_entity_creation_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_ENTITY_CREATION_ADDRESS")?.parse()?;
    let (mut client, peer, width) = connect_ped_task_peer(address).await?;
    let (mut observer, _, _) = connect_ped_task_peer(address).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, range) = read_message(grant.data()).context("object ID grant")?;
    let player = u16::from_le_bytes(range[2..4].try_into()?) + 1;
    let vehicle = player + 1;
    let object = vehicle + 1;
    let ped = object + 1;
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
        vehicle,
        Some(0),
        vec![
            (width, 110),
            (32, rage_hash(MODEL_VEHICLE.bytes()).into()),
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
    )
    .await?;
    send_event(&mut client, peer, b"entity_create:request\0", &(vehicle,))?;
    let object_fields = [
        rage_hash(MODEL_OBJECT.bytes()).to_le_bytes(),
        1.25_f32.to_le_bytes(),
        (-2.5_f32).to_le_bytes(),
        3.75_f32.to_le_bytes(),
    ]
    .concat();
    let object_token = expect_creation(
        &mut client,
        0x509d_5878_eb39_e842,
        &[&object_fields, &[1, 0, 1]],
    )
    .await?;
    let ped_fields = [
        u32::from(vehicle).to_le_bytes(),
        7_i32.to_le_bytes(),
        rage_hash(MODEL_PED.bytes()).to_le_bytes(),
        (-1_i32).to_le_bytes(),
    ]
    .concat();
    let ped_token =
        expect_creation(&mut client, 0x7dd9_5987_4c1f_d534, &[&ped_fields, &[0, 1]]).await?;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(250),
            next_kind(&mut observer, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    let (handles,): (Vec<i32>,) = receipt(&mut client, b"entity_create:requested\0").await?;
    ensure!(handles.len() == 2 && handles[0] != handles[1]);
    send_created(
        &mut client,
        peer,
        width,
        (object, 5, object_token),
        &[
            (width, 44),
            (5, 4),
            (32, rage_hash(MODEL_OBJECT.bytes()).into()),
            (7, 0),
            (2, 0),
        ],
    )
    .await?;
    send_created(
        &mut client,
        peer,
        width,
        (ped, 6, ped_token),
        &[
            (width, 104),
            (2, 0),
            (4, 7),
            (32, rage_hash(MODEL_PED.bytes()).into()),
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
    send_event(
        &mut client,
        peer,
        b"entity_create:resolve\0",
        &(object, ped),
    )?;
    let (matched,): (bool,) = receipt(&mut client, b"entity_create:resolved\0").await?;
    assert!(matched);
    assert!(
        tokio::time::timeout(
            Duration::from_millis(250),
            next_kind(&mut client, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    println!("ENTITY-CREATION-WIRE|width={width}|create-packets=2|resolved-handles=2");
    Ok(())
}

async fn expect_creation(
    client: &mut Host<StdUdpSocket>,
    hash: u64,
    payload: &[&[u8]],
) -> Result<u32> {
    let (channel, packet) = next_kind(client, packet_type("msgRpcNative")).await;
    assert_eq!(channel, GAME_CHANNEL);
    let (_, data) = read_message(packet.data()).context("creation RPC")?;
    assert_eq!(&data[..8], &hash.to_le_bytes());
    assert_eq!(
        &data[8..12],
        &rage_hash(b"entity_create_probe".iter().copied()).to_le_bytes()
    );
    assert_eq!(&data[16..], payload.concat());
    Ok(u32::from_le_bytes(data[12..16].try_into()?))
}

fn send_event(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    name: &[u8],
    args: &impl serde::Serialize,
) -> Result<()> {
    let args = rmp_serde::to_vec(args)?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    client.flush();
    Ok(())
}

async fn receipt<T: serde::de::DeserializeOwned>(
    client: &mut Host<StdUdpSocket>,
    name: &[u8],
) -> Result<T> {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).context("probe event")?;
            if body.get(4..4 + name.len()) == Some(name) {
                return Ok(rmp_serde::from_slice(&body[4 + name.len()..])?);
            }
        }
    })
    .await?
}

async fn send_created(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    (object, kind, token): (u16, u8, u32),
    tree: &[(usize, u64)],
) -> Result<()> {
    let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
    let bytes = bits.div_ceil(8);
    let mut fields = vec![
        (3, 1),
        (16, 14),
        (width, object.into()),
        (32, token.into()),
        (4, kind.into()),
        (12, bytes as u64),
    ];
    fields.extend_from_slice(tree);
    fields.push((bytes * 8 - bits, 0));
    send_transform_test_clones(client, peer, &fields);
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}
