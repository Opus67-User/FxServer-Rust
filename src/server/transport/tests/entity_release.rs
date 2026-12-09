use super::{
    heli_health::{append_clone_payload, connect_aircraft_comparison_peer},
    *,
};

#[tokio::test]
#[ignore = "requires an isolated loopback OneSync entity release fixture"]
async fn drives_entity_release_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_ENTITY_RELEASE_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?);
    let (mut client, peer, extended) = connect_aircraft_comparison_peer(address, guid).await?;
    let width = if extended { 16 } else { 13 };
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let player = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
    let mut player_payload = vec![(width, 5), (5, 0b11001), (14, 0)];
    let mut record = vec![(3, 1), (16, 13), (width, player.into()), (32, 0), (4, 11)];
    append_clone_payload(&mut record, &mut player_payload);
    send_transform_test_clones(&mut client, peer, &record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;

    for (offset, population, phase) in [(1, 7, "mission"), (2, 5, "ambient"), (3, 2, "parked")] {
        let object = player + offset;
        let mut payload = vec![
            (width, 110),
            (32, rage_hash("blista".bytes()).into()),
            (4, population),
            (16, 0),
            (1, 0),
            (19, 1000),
            (3, 0),
            (32, 0),
            (3, 0),
            (width, 1),
            (1, 1),
            (8, 0),
        ];
        let mut record = vec![
            (3, 5),
            (32, u64::from(offset) * 7),
            (3, 1),
            (16, 14),
            (width, object.into()),
            (32, 0),
            (4, 0),
        ];
        append_clone_payload(&mut record, &mut payload);
        send_transform_test_clones(&mut client, peer, &record);
        next_kind(&mut client, packet_type("msgPackedAcks")).await;
        let name = b"entity_release:probe\0";
        let args = rmp_serde::to_vec(&(object, phase))?;
        client.peer_mut(peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &args],
            ),
        )?;
        client.flush();
        let (_, packet) = next_kind(&mut client, packet_type("msgNetEvent")).await;
        let (_, body) = read_message(packet.data()).unwrap();
        let (event, _) = split_client_event(&body[2..]).unwrap();
        assert_eq!(event, b"entity_release:done");
    }
    Ok(())
}
