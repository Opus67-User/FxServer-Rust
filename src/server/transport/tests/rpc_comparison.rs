use super::*;

pub(super) async fn expect_vehicle_setters(
    client: &mut Host<StdUdpSocket>,
    resource: u32,
    context: u32,
) {
    let body_health = 725.5_f32.to_le_bytes();
    let dirt = 8.5_f32.to_le_bytes();
    let colour_combinations = 7_i32.to_le_bytes();
    let primary = [18, 52, 86].map(i32::to_le_bytes);
    let secondary = [101, 67, 33].map(i32::to_le_bytes);
    let colours = [12, 34].map(i32::to_le_bytes);
    let door = 2_i32.to_le_bytes();
    let lock = 3_i32.to_le_bytes();
    let cases: [(u64, &[&[u8]]); 10] = [
        (0xcde5_e70c_1ddb_954c, &[&[1]]),
        (0xb77d_05ac_8c78_aadb, &[&body_health]),
        (0x33e8_cd33_22e2_fe31, &[&colour_combinations]),
        (0x4f1d_4be3_a7f2_4601, &[&colours[0], &colours[1]]),
        (
            0x7141_766f_91d1_5bea,
            &[&primary[0], &primary[1], &primary[2]],
        ),
        (
            0x36ce_d73b_fed8_9754,
            &[&secondary[0], &secondary[1], &secondary[2]],
        ),
        (0x79d3_b596_fe44_ee8b, &[&dirt]),
        (0xd4d4_f6a4_ab57_5a33, &[&door, &[0]]),
        (0xb664_292e_aecf_7fa6, &[&lock]),
        (0x95a8_8f0b_409c_da47, &[&[7, 0], b"FX38781"]),
    ];
    for (hash, fields) in cases {
        for _ in 0..2 {
            expect_rpc(client, hash, resource, context, fields).await;
        }
    }
    for text in [b"125".as_slice(), b"METAMETH", b"TABLE"] {
        let size = (text.len() as u16).to_le_bytes();
        expect_rpc(
            client,
            0x95a8_8f0b_409c_da47,
            resource,
            context,
            &[&size, text],
        )
        .await;
    }
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust vehicle RPC fixture"]
async fn drives_vehicle_rpc_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_VEHICLE_RPC_ADDRESS")?.parse()?;
    let (mut first, first_peer, _) = connect_rpc_comparison_peer(server, 424_251).await?;
    let (mut second, _, _) = connect_rpc_comparison_peer(server, 424_252).await?;
    let name = b"vehicle_rpc:probe\0";
    first.peer_mut(first_peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &[0x90]],
        ),
    )?;
    first.flush();

    let (owner, observer, (channel, create)) = tokio::select! {
        packet = next_kind(&mut first, packet_type("msgRpcNative")) => (&mut first, &mut second, packet),
        packet = next_kind(&mut second, packet_type("msgRpcNative")) => (&mut second, &mut first, packet),
    };
    assert_eq!(channel, GAME_CHANNEL);
    let resource = rage_hash(b"native_vehicle_rpc".iter().copied());
    let (_, body) = read_message(create.data()).unwrap();
    assert_eq!(&body[..8], &0xaf35_d0d2_5830_51b0_u64.to_le_bytes());
    assert_eq!(&body[8..12], &resource.to_le_bytes());
    let token = u32::from_le_bytes(body[12..16].try_into().unwrap());
    expect_vehicle_setters(owner, resource, token | 0x8000_0000).await;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(observer, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    Ok(())
}

pub(super) async fn expect_ped_setters(
    client: &mut Host<StdUdpSocket>,
    resource: u32,
    context: u32,
) {
    let component = [11, 18, 3, 1].map(i32::to_le_bytes).concat();
    let face = [3_i32.to_le_bytes(), (-0.5_f32).to_le_bytes()].concat();
    let blend = [21, 22, 23, 31, 32, 33].map(i32::to_le_bytes).concat();
    let mixes = [0.25, 0.5, 0.75].map(f32::to_le_bytes).concat();
    let overlay = [5, 7].map(i32::to_le_bytes).concat();
    let overlay_color = [5, 2, 13, 14].map(i32::to_le_bytes).concat();
    let prop = [1, 16, 5].map(i32::to_le_bytes).concat();
    let cases: [(u64, &[&[u8]]); 11] = [
        (0x0943_e5b8_e078_e76e, &[&2_i32.to_le_bytes()]),
        (0x262b_14f4_8d29_de80, &[&component]),
        (0x45ee_e615_8080_6d63, &[]),
        (0x50b5_6988_b170_afdf, &[&12_i32.to_le_bytes()]),
        (0x71a5_c1db_a060_049e, &[&face]),
        (0x9414_e18b_9434_c2fe, &[&blend, &mixes, &[1]]),
        (0x48f4_4967_fa05_cc1e, &[&overlay, &0.625_f32.to_le_bytes()]),
        (0x497b_f74a_7b9c_b952, &[&overlay_color]),
        (0x9337_6b65_a266_eb5f, &[&prop, &[1]]),
        (0xc8a9_481a_01e6_3c28, &[&1_i32.to_le_bytes()]),
        (0xc44a_a053_45c9_92c6, &[]),
    ];
    for (hash, fields) in cases {
        for _ in 0..2 {
            expect_rpc(client, hash, resource, context, fields).await;
        }
    }
    let blend = [41, 42, 43, 51, 52, 53].map(i32::to_le_bytes).concat();
    expect_rpc(
        client,
        0x9414_e18b_9434_c2fe,
        resource,
        context,
        &[&blend, &mixes, &[0]],
    )
    .await;
    expect_rpc(
        client,
        0x71a5_c1db_a060_049e,
        resource,
        context,
        &[&2_i32.to_le_bytes(), &0_f32.to_le_bytes()],
    )
    .await;
}

pub(super) async fn expect_ped_inventory(
    client: &mut Host<StdUdpSocket>,
    resource: u32,
    context: u32,
) {
    let pistol = 0x1b06_d571_u32.to_le_bytes();
    let clip = 0xfed0_fd71_u32.to_le_bytes();
    let ammo = 42_i32.to_le_bytes();
    let negative_ammo = (-7_i32).to_le_bytes();
    let cases: [(u64, &[&[u8]]); 7] = [
        (0xd966_d51a_a5b2_8bb9, &[&pistol, &clip]),
        (0xbf0f_d6e5_6c96_4fcb, &[&pistol, &ammo, &[1, 0]]),
        (0xf25d_f915_fa38_c5f3, &[&[1]]),
        (0x1e8b_e90c_74fb_4c09, &[&pistol, &clip]),
        (0x4899_cb08_8edf_59b8, &[&pistol]),
        (0xadf6_92b2_5497_7c0c, &[&pistol, &[1]]),
        (0x14e5_6bc5_b5db_6a19, &[&pistol, &negative_ammo]),
    ];
    for (hash, fields) in cases {
        for _ in 0..2 {
            expect_rpc(client, hash, resource, context, fields).await;
        }
    }
    let no_ammo = 0_i32.to_le_bytes();
    expect_rpc(
        client,
        0xbf0f_d6e5_6c96_4fcb,
        resource,
        context,
        &[&pistol, &no_ammo, &[0, 2]],
    )
    .await;
    expect_rpc(
        client,
        0x14e5_6bc5_b5db_6a19,
        resource,
        context,
        &[&pistol, &no_ammo],
    )
    .await;
}

pub(super) async fn expect_ped_task_resets(
    client: &mut Host<StdUdpSocket>,
    resource: u32,
    context: u32,
) {
    for hash in [
        0xe1ef_3c12_16af_f2cd,
        0xaaa3_4f8a_7cb3_2098,
        0x176c_ecf6_f920_d707,
        0xe1ef_3c12_16af_f2cd,
    ] {
        for _ in 0..2 {
            expect_rpc(client, hash, resource, context, &[]).await;
        }
    }
}

pub(super) async fn expect_ped_protection(
    client: &mut Host<StdUdpSocket>,
    resource: u32,
    context: u32,
) {
    let cases: [(u64, &[&[u8]]); 10] = [
        (0xcea0_4d83_1352_64cc, &[&175_i32.to_le_bytes()]),
        (0xcea0_4d83_1352_64cc, &[&(-7_i32).to_le_bytes()]),
        (0xb128_3770_56a5_4e2a, &[&[1]]),
        (0xb128_3770_56a5_4e2a, &[&[2]]),
        (0x1913_fe4c_bf41_c463, &[&42_i32.to_le_bytes(), &[1]]),
        (0x1913_fe4c_bf41_c463, &[&43_i32.to_le_bytes(), &[0]]),
        (0xc1e8_a365_bf3b_29f2, &[&55_i32.to_le_bytes(), &[0]]),
        (0xc1e8_a365_bf3b_29f2, &[&56_i32.to_le_bytes(), &[255]]),
        (0x1913_fe4c_bf41_c463, &[&(-33_i32).to_le_bytes(), &[1]]),
        (0xcea0_4d83_1352_64cc, &[&0_i32.to_le_bytes()]),
    ];
    for (hash, fields) in cases {
        expect_rpc(client, hash, resource, context, fields).await;
    }
}

async fn drive_ped_probe(
    server: SocketAddr,
    name: &[u8],
) -> Result<(Host<StdUdpSocket>, Host<StdUdpSocket>, u32)> {
    let guid = u64::from(getrandom::u32()?) * 2;
    let (mut owner, owner_peer, extended_ids) = connect_rpc_comparison_peer(server, guid).await?;
    owner
        .peer_mut(owner_peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    owner.flush();
    let (_, grant) = next_kind(&mut owner, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let object_id = u16::from_le_bytes(ranges[2..4].try_into().unwrap()) + 1;
    let (mut observer, observer_peer, _) = connect_rpc_comparison_peer(server, guid + 1).await?;
    let id_width: usize = if extended_ids { 16 } else { 13 };
    let tree_bytes = (id_width + 19).div_ceil(8);
    send_transform_test_clones(
        &mut owner,
        owner_peer,
        &[
            (3, 1),
            (16, 14),
            (id_width, u64::from(object_id)),
            (32, 0),
            (4, 11),
            (12, tree_bytes as u64),
            (id_width, 5),
            (5, 0b11001),
            (tree_bytes * 8 - id_width - 5, 0),
        ],
    );
    next_kind(&mut owner, packet_type("msgPackedAcks")).await;

    let payload = rmp_serde::to_vec(&(object_id,))?;
    observer.peer_mut(observer_peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &payload],
        ),
    )?;
    observer.flush();
    Ok((owner, observer, u32::from(object_id)))
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped appearance fixture"]
async fn drives_ped_appearance_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_RPC_ADDRESS")?.parse()?;
    let (mut owner, observer, context) = drive_ped_probe(server, b"ped_appearance:probe\0").await?;
    let resource = rage_hash(b"native_ped_appearance".iter().copied());
    expect_ped_setters(&mut owner, resource, context).await;
    expect_no_observer_rpc(observer).await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped inventory fixture"]
async fn drives_ped_inventory_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_INVENTORY_ADDRESS")?.parse()?;
    let (mut owner, observer, context) = drive_ped_probe(server, b"ped_weapon:probe\0").await?;
    let resource = rage_hash(b"native_ped_weapon".iter().copied());
    expect_ped_inventory(&mut owner, resource, context).await;
    expect_no_observer_rpc(observer).await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped task reset fixture"]
async fn drives_ped_task_reset_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_TASK_RESET_ADDRESS")?.parse()?;
    let (mut owner, observer, context) = drive_ped_probe(server, b"ped_task_reset:probe\0").await?;
    let resource = rage_hash(b"native_ped_task_reset".iter().copied());
    expect_ped_task_resets(&mut owner, resource, context).await;
    expect_no_observer_rpc(observer).await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped protection fixture"]
async fn drives_ped_protection_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_PROTECTION_ADDRESS")?.parse()?;
    let (mut owner, observer, context) = drive_ped_probe(server, b"ped_protection:probe\0").await?;
    let resource = rage_hash(b"native_ped_protection".iter().copied());
    expect_ped_protection(&mut owner, resource, context).await;
    expect_no_observer_rpc(observer).await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust player control RPC fixture"]
async fn drives_player_control_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PLAYER_CONTROL_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?) * 2;
    let (mut owner, _, _) = connect_rpc_comparison_peer(server, guid).await?;
    let (mut observer, peer, _) = connect_rpc_comparison_peer(server, guid + 1).await?;
    let name = b"player_control:probe\0";
    let args = rmp_serde::to_vec(&(0_u8,))?;
    observer.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    observer.flush();
    let target = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, receipt) = next_kind(&mut observer, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(receipt.data()).unwrap();
            let (name, args) = split_client_event(&body[2..]).unwrap();
            if name == b"player_control:target" {
                let (target,): (u16,) = rmp_serde::from_slice(args)?;
                break Ok::<_, anyhow::Error>(target);
            }
        }
    })
    .await??;
    let stock = include_str!("../../../../tests/fixtures/onesync-player-control/stock-wire.log");
    for expected in stock.lines() {
        use std::fmt::Write as _;

        let (channel, packet) = next_kind(&mut owner, packet_type("msgRpcNative")).await;
        assert_eq!(channel, GAME_CHANNEL);
        let (_, body) = read_message(packet.data()).unwrap();
        assert_eq!(body[12..14], target.to_le_bytes());
        let mut observed = String::new();
        for byte in body[..12].iter().chain(&body[14..]) {
            write!(observed, "{byte:02x}")?;
        }
        assert_eq!(observed, expected);
    }
    expect_no_observer_rpc(owner).await;
    expect_no_observer_rpc(observer).await;
    Ok(())
}
