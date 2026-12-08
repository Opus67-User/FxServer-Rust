use super::*;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust entity physics fixture"]
async fn drives_entity_physics_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_ENTITY_PHYSICS_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?) * 2;
    let mut ped_owner = RpcComparisonPeer::connect(server, guid).await?;
    let mut vehicle_owner = RpcComparisonPeer::connect(server, guid + 1).await?;
    ped_owner.create_player().await;
    vehicle_owner.create_player().await;
    let ped = ped_owner.first_object;
    let vehicle = vehicle_owner.first_object + 1;
    vehicle_owner.create_automobile(vehicle).await;

    let name = b"entity_physics:probe\0";
    let args = rmp_serde::to_vec(&(ped, vehicle))?;
    ped_owner.host.peer_mut(ped_owner.peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    ped_owner.host.flush();

    let resource = rage_hash("native_entity_physics".bytes());
    let check_vehicle_owner = async {
        let force_cases = [
            (
                3,
                [10.25, -20.5, 37.75, -1.5, 2.25, -3.5],
                2,
                [1, 0, 2, 255, 0],
            ),
            (-1, [-2.0, 3.25, 4.5, 5.5, -6.5, 7.5], -3, [1, 2, 0, 1, 254]),
            (1, [0.0; 6], 0, [0; 5]),
        ];
        for (force_type, vectors, component, flags) in force_cases {
            expect_rpc(
                &mut vehicle_owner.host,
                0xc5f6_8be9_613e_2d18,
                resource,
                u32::from(vehicle),
                &[
                    &i32::to_le_bytes(force_type),
                    vectors.map(f32::to_le_bytes).as_flattened(),
                    &i32::to_le_bytes(component),
                    &flags,
                ],
            )
            .await;
        }
    };
    let check_ped_owner = async {
        for (times_and_type, flags) in [
            ([100, 500, 2], [1, 2, 0]),
            ([-1, 1300, -3], [0, 255, 1]),
            ([0, 0, 0], [0, 0, 0]),
        ] {
            expect_rpc(
                &mut ped_owner.host,
                0xae99_fb95_5581_844a,
                resource,
                u32::from(ped),
                &[times_and_type.map(i32::to_le_bytes).as_flattened(), &flags],
            )
            .await;
        }
        let fall_cases = [
            (
                [200, 500, 1],
                [5.25, 6.5, -7.75, 1.5, 2.25, 3.5, 4.75, -5.0, 6.25, 7.5],
            ),
            (
                [-1, 1400, -2],
                [
                    -8.5, 9.25, 10.0, -11.5, 12.25, 13.5, 14.75, 15.0, -16.25, 17.5,
                ],
            ),
            (
                [400, 800, 0],
                [1.5, -2.75, 3.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ),
        ];
        for (times_and_type, vectors) in fall_cases {
            expect_rpc(
                &mut ped_owner.host,
                0xd766_32d9_9e49_66c8,
                resource,
                u32::from(ped),
                &[
                    times_and_type.map(i32::to_le_bytes).as_flattened(),
                    vectors.map(f32::to_le_bytes).as_flattened(),
                ],
            )
            .await;
        }
    };
    tokio::join!(check_vehicle_owner, check_ped_owner);
    tokio::join!(
        expect_no_observer_rpc(ped_owner.host),
        expect_no_observer_rpc(vehicle_owner.host),
    );
    Ok(())
}
