use super::*;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped movement fixture"]
async fn drives_ped_movement_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_MOVEMENT_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?) * 2;
    let mut owner = RpcComparisonPeer::connect(server, guid).await?;
    let mut target_owner = RpcComparisonPeer::connect(server, guid + 1).await?;
    owner.create_player().await;
    target_owner.create_player().await;

    let ped = u32::from(owner.first_object);
    let target = u32::from(target_owner.first_object).to_le_bytes();
    let name = b"ped_movement:probe\0";
    let args = rmp_serde::to_vec(&(owner.first_object, target_owner.first_object))?;
    target_owner.host.peer_mut(target_owner.peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    target_owner.host.flush();

    let resource = rage_hash("native_ped_movement".bytes());
    let calls: [(u64, &[&[u8]]); 9] = [
        (
            0xd76b_57b4_4f1e_6f8b,
            &[
                &10.25_f32.to_le_bytes(),
                &(-20.5_f32).to_le_bytes(),
                &37.75_f32.to_le_bytes(),
                &1.5_f32.to_le_bytes(),
                &(-1_i32).to_le_bytes(),
                &180.25_f32.to_le_bytes(),
                &0.5_f32.to_le_bytes(),
            ],
        ),
        (
            0xd76b_57b4_4f1e_6f8b,
            &[
                &(-2.0_f32).to_le_bytes(),
                &3.25_f32.to_le_bytes(),
                &4.5_f32.to_le_bytes(),
                &2.0_f32.to_le_bytes(),
                &250_i32.to_le_bytes(),
                &(-90.0_f32).to_le_bytes(),
                &1.25_f32.to_le_bytes(),
            ],
        ),
        (
            0xd76b_57b4_4f1e_6f8b,
            &[
                &10.0_f32.to_le_bytes(),
                &20.0_f32.to_le_bytes(),
                &30.0_f32.to_le_bytes(),
                &[0; 16],
            ],
        ),
        (
            0x5bc4_48cb_78fa_3e88,
            &[
                &5.25_f32.to_le_bytes(),
                &6.5_f32.to_le_bytes(),
                &7.75_f32.to_le_bytes(),
                &1.5_f32.to_le_bytes(),
                &target,
                &[1],
                &(-24_i32).to_le_bytes(),
                &50.5_f32.to_le_bytes(),
            ],
        ),
        (
            0x5bc4_48cb_78fa_3e88,
            &[
                &8.5_f32.to_le_bytes(),
                &(-9.25_f32).to_le_bytes(),
                &10.0_f32.to_le_bytes(),
                &2.5_f32.to_le_bytes(),
                &target,
                &[2],
                &256_i32.to_le_bytes(),
                &1.25_f32.to_le_bytes(),
            ],
        ),
        (
            0x6a07_1245_eb0d_1882,
            &[
                &target,
                &5000_i32.to_le_bytes(),
                &4.5_f32.to_le_bytes(),
                &1.75_f32.to_le_bytes(),
                &2.25_f32.to_le_bytes(),
                &(-1_i32).to_le_bytes(),
            ],
        ),
        (
            0x6a07_1245_eb0d_1882,
            &[
                &target,
                &(-1_i32).to_le_bytes(),
                &0.5_f32.to_le_bytes(),
                &3.0_f32.to_le_bytes(),
                &1_073_741_824_i32.to_le_bytes(),
                &17_i32.to_le_bytes(),
            ],
        ),
        (
            0xf2ea_b319_79a7_f910,
            &[
                &1200_i32.to_le_bytes(),
                &target,
                &(-1_i32).to_le_bytes(),
                &[0],
            ],
        ),
        (
            0xf2ea_b319_79a7_f910,
            &[
                &(-1_i32).to_le_bytes(),
                &target,
                &500_i32.to_le_bytes(),
                &[255],
            ],
        ),
    ];
    for (hash, fields) in calls {
        expect_rpc(&mut owner.host, hash, resource, ped, fields).await;
    }
    tokio::join!(
        expect_no_observer_rpc(owner.host),
        expect_no_observer_rpc(target_owner.host),
    );
    Ok(())
}
