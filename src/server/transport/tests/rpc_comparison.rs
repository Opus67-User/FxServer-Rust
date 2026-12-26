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
