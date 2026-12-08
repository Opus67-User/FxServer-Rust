use super::*;
use anyhow::ensure;

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust ped animation fixture"]
async fn drives_ped_animation_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_PED_ANIMATION_ADDRESS")?.parse::<SocketAddr>()?;
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let (mut owner, peer, width) = ped_script_task::connect_ped_task_peer(server).await?;
    let (observer, _, _) = ped_script_task::connect_ped_task_peer(server).await?;
    owner
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    owner.flush();
    let (_, grant) = next_kind(&mut owner, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let object = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
    ped_script_task::send_clone_tree(
        &mut owner,
        peer,
        width,
        object,
        Some(11),
        vec![(width, 5), (5, 0b11001), (14, 0)],
    )
    .await?;

    let name = b"ped_animation:probe\0";
    let args = rmp_serde::to_vec(&(object,))?;
    owner.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    owner.flush();

    let resource = rage_hash("native_ped_animation".bytes());
    let position_words = [1.25_f32, -2.0, 3.5, 4.0, -5.0, 6.5, 7.0, -8.0].map(f32::to_bits);
    let advanced = position_words
        .into_iter()
        .chain([(-250_i32) as u32, 513, 0.125_f32.to_bits(), 21, 22])
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let basic = [
        1.5_f32.to_bits(),
        (-2.25_f32).to_bits(),
        (-1_i32) as u32,
        49,
        0.75_f32.to_bits(),
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .chain([1, 0, 3])
    .collect::<Vec<_>>();
    let empty_basic = [0; 23];

    let receive = async {
        for (hash, dictionary, clip, body) in [
            (
                0xea47_fe37_1916_5b94,
                &b"anim"[..],
                &b"clip"[..],
                basic.as_slice(),
            ),
            (
                0xea47_fe37_1916_5b94,
                &b"22"[..],
                &b"clip"[..],
                basic.as_slice(),
            ),
            (
                0x83cd_b10e_a29b_370b,
                &b"adv"[..],
                &b"\xffclip"[..],
                advanced.as_slice(),
            ),
            (
                0x83cd_b10e_a29b_370b,
                &b"adv"[..],
                &b"raw"[..],
                advanced.as_slice(),
            ),
            (
                0xea47_fe37_1916_5b94,
                &b""[..],
                &b""[..],
                empty_basic.as_slice(),
            ),
        ] {
            expect_rpc(
                &mut owner,
                hash,
                resource,
                u32::from(object),
                &[
                    &(dictionary.len() as u16).to_le_bytes(),
                    dictionary,
                    &(clip.len() as u16).to_le_bytes(),
                    clip,
                    body,
                ],
            )
            .await;
        }
        expect_no_observer_rpc(owner).await;
    };
    tokio::join!(receive, expect_no_observer_rpc(observer));
    Ok(())
}
