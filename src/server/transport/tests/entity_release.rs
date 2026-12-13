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
    let player = spawn_group_player(&mut client, peer, width).await?;

    for (offset, population, phase) in [(1, 7, "mission"), (2, 5, "ambient"), (3, 2, "parked")] {
        let object = player + offset;
        let record = vehicle_record(object, width, population, offset);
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

pub(super) async fn spawn_group_player(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
) -> Result<u16> {
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let player = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
    let mut player_payload = vec![(width, 5), (5, 0b11001), (14, 0)];
    let mut record = vec![(3, 1), (16, 13), (width, player.into()), (32, 0), (4, 11)];
    append_clone_payload(&mut record, &mut player_payload);
    send_transform_test_clones(client, peer, &record);
    next_kind(client, packet_type("msgPackedAcks")).await;

    Ok(player)
}

pub(super) fn vehicle_record(
    object: u16,
    width: usize,
    population: u64,
    offset: u16,
) -> Vec<(usize, u64)> {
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
    record
}

#[tokio::test]
#[ignore = "requires an isolated loopback onesync_owner_group resource"]
async fn drives_four_peer_ownership_comparison() -> Result<()> {
    let address = std::env::var("FX_OWNER_GROUP_ADDRESS")?.parse()?;
    let mut peers = Vec::new();
    let mut object = 0;
    for index in 0..4 {
        let guid = u64::from(getrandom::u32()?);
        let (mut client, peer, extended) = connect_aircraft_comparison_peer(address, guid).await?;
        let width = if extended { 16 } else { 13 };
        let player = spawn_group_player(&mut client, peer, width).await?;
        if index == 0 {
            object = player + 1;
            send_transform_test_clones(&mut client, peer, &vehicle_record(object, width, 7, 1));
            next_kind(&mut client, packet_type("msgPackedAcks")).await;
        }
        peers.push((client, peer, width));
    }
    for (stage, from, to) in [
        ("initial", 0, 0),
        ("second", 0, 2),
        ("stale", 0, 3),
        ("third", 1, 3),
        ("final", 2, 4),
    ] {
        let (client, peer, width) = &mut peers[from];
        if to != 0 {
            send_transform_test_clones(client, *peer, &[(3, 4), (16, to), (*width, object.into())]);
        }
        tokio::time::sleep(Duration::from_millis(650)).await;
        let name = b"owner_group:view\0";
        let args = rmp_serde::to_vec(&(stage, object))?;
        let (client, peer, _) = &mut peers[0];
        client.peer_mut(*peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &args],
            ),
        )?;
        client.flush();
        tokio::time::sleep(Duration::from_millis(250)).await;
        for (client, _, _) in &mut peers {
            while client.service()?.is_some() {}
        }
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    Ok(())
}
