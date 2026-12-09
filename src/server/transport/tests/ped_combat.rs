use super::*;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped combat fixture"]
async fn drives_ped_combat_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_COMBAT_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?) * 2;
    let mut owner = RpcComparisonPeer::connect(server, guid).await?;
    let mut observer = RpcComparisonPeer::connect(server, guid + 1).await?;
    owner.create_player().await;
    observer.create_player().await;
    let ped = owner.first_object;
    let target = observer.first_object;
    let vehicle = target + 1;
    observer.create_automobile(vehicle).await;

    let name = b"ped_combat:probe\0";
    let args = rmp_serde::to_vec(&(ped, target, vehicle))?;
    observer.host.peer_mut(observer.peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    observer.host.flush();

    let resource = rage_hash("native_ped_combat".bytes());
    let target = u32::from(target).to_le_bytes();
    let vehicle = u32::from(vehicle).to_le_bytes();
    let named_pattern = 0x9216_04d3_u32.to_le_bytes();
    let numeric_pattern = 0x8123_4567_u32.to_le_bytes();
    let drive_position = [10.25_f32, -20.5, 37.75, 12.5].map(f32::to_le_bytes);
    let drive_hash_position = [-2.0_f32, 3.25, 4.5, 21.75].map(f32::to_le_bytes);
    let coord_position = [5.25_f32, -6.5, 7.75].map(f32::to_le_bytes);
    let coord_hash_position = [8.5_f32, 9.25, -10.0].map(f32::to_le_bytes);
    let coord_omitted_position = [1.0_f32, 2.0, 3.0].map(f32::to_le_bytes);
    let cases: [(u64, &[&[u8]]); 11] = [
        (
            0xf166_e484_07ba_c484,
            &[&target, &(-1_i32).to_le_bytes(), &16_i32.to_le_bytes()],
        ),
        (
            0xf166_e484_07ba_c484,
            &[&target, &12_i32.to_le_bytes(), &0_i32.to_le_bytes()],
        ),
        (
            0x2f8a_f0e8_2773_a171,
            &[
                &target,
                &vehicle,
                drive_position.as_flattened(),
                &(-8_i32).to_le_bytes(),
                &[2],
                &named_pattern,
            ],
        ),
        (
            0x2f8a_f0e8_2773_a171,
            &[
                &target,
                &vehicle,
                drive_hash_position.as_flattened(),
                &5_i32.to_le_bytes(),
                &[255],
                &numeric_pattern,
            ],
        ),
        (0x72c8_9646_4915_d1b1, &[&target]),
        (0x72c8_9646_4915_d1b1, &[&target]),
        (
            0x46a6_cc01_e082_6106,
            &[
                coord_position.as_flattened(),
                &500_i32.to_le_bytes(),
                &named_pattern,
            ],
        ),
        (
            0x46a6_cc01_e082_6106,
            &[
                coord_hash_position.as_flattened(),
                &(-1_i32).to_le_bytes(),
                &numeric_pattern,
            ],
        ),
        (
            0x46a6_cc01_e082_6106,
            &[coord_omitted_position.as_flattened(), &[0; 8]],
        ),
        (
            0x08da_95e8_298a_e772,
            &[&target, &700_i32.to_le_bytes(), &named_pattern],
        ),
        (
            0x08da_95e8_298a_e772,
            &[&target, &(-1_i32).to_le_bytes(), &numeric_pattern],
        ),
    ];
    for (hash, fields) in cases {
        expect_rpc(&mut owner.host, hash, resource, u32::from(ped), fields).await;
    }
    tokio::join!(
        expect_no_observer_rpc(owner.host),
        expect_no_observer_rpc(observer.host),
    );
    Ok(())
}
