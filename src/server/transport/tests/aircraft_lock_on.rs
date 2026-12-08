use super::{
    aircraft_controls::aircraft_creation,
    heli_health::{append_clone_payload, connect_aircraft_comparison_peer},
    *,
};

#[tokio::test]
#[ignore = "requires an isolated loopback OneSync aircraft lock-on fixture"]
async fn drives_aircraft_lock_on_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_AIRCRAFT_LOCK_ON_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?);
    let (mut client, peer, extended_ids) = connect_aircraft_comparison_peer(address, guid).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let plane = u16::from_le_bytes(ranges[2..4].try_into()?) + 1;
    let player = plane + 1;
    let width = if extended_ids { 16 } else { 13 };

    let mut player_payload = vec![(width, 5), (5, 0b11001), (14, 0)];
    let mut player_record = vec![(3, 1), (16, 13), (width, player.into()), (32, 0), (4, 11)];
    append_clone_payload(&mut player_record, &mut player_payload);
    send_transform_test_clones(&mut client, peer, &player_record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;

    let mut creation = aircraft_creation(width, "lazer");
    creation.extend([
        (2, 0b10),
        (6, 0),
        (1, 1),
        (width, 24),
        (3, 5),
        (21, 0),
        (7, 0),
    ]);
    let mut plane_record = vec![(3, 1), (16, 14), (width, plane.into()), (32, 0), (4, 9)];
    append_clone_payload(&mut plane_record, &mut creation);
    send_transform_test_clones(&mut client, peer, &plane_record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;
    report(&mut client, peer, plane, "created").await?;

    let optional = |flags, first_list, second_list| {
        let mut node = vec![(3, 2), (4, flags), (7, 0), (1, u64::from(first_list))];
        if first_list {
            node.extend([(64, 0), (27, 0)]);
        }
        node.push((1, u64::from(second_list)));
        if second_list {
            node.extend([(64, 0), (27, 0)]);
        }
        if flags & 8 != 0 {
            node.extend([(width, 5), (12, 0)]);
        }
        if flags & 4 != 0 {
            node.push((width, 0));
        }
        if flags & 2 != 0 {
            node.push((8, 0));
        }
        if flags & 1 != 0 {
            node.push((8, 0));
        }
        node.extend([(3, 0b100), (width, player.into()), (2, 3), (5, 0)]);
        node
    };
    let present = vec![
        (3, 2),
        (13, 0),
        (3, 0b100),
        (width, player.into()),
        (2, 2),
        (5, 0),
    ];
    let missing = vec![
        (3, 2),
        (13, 0),
        (3, 0b100),
        (width, (plane + 5).into()),
        (2, 1),
        (5, 0),
    ];
    for (index, (phase, node)) in [
        ("present", present),
        ("first_list", optional(0, true, false)),
        ("second_list", optional(0, false, true)),
        ("damage", optional(8, false, false)),
        ("broken", optional(4, false, false)),
        ("broken_rotors", optional(2, false, false)),
        ("rotors", optional(1, false, false)),
        ("all", optional(15, true, true)),
        ("missing", missing),
        ("cleared", vec![(24, 0)]),
    ]
    .into_iter()
    .enumerate()
    {
        let length: usize = node.iter().map(|(bits, _)| *bits).sum();
        let mut payload = vec![(3, 0b010), (6, 0), (1, 1), (width, length as u64)];
        payload.extend(node);
        payload.push((7, 0));
        let mut record = vec![
            (3, 5),
            (32, (index as u64 + 1) * 7),
            (3, 2),
            (16, 14),
            (width, plane.into()),
        ];
        append_clone_payload(&mut record, &mut payload);
        send_transform_test_clones(&mut client, peer, &record);
        next_kind(&mut client, packet_type("msgPackedAcks")).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        report(&mut client, peer, plane, phase).await?;
    }
    Ok(())
}

async fn report(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object: u16,
    phase: &str,
) -> Result<()> {
    let name = b"aircraft_lock_on:probe\0";
    let args = rmp_serde::to_vec(&(object, phase))?;
    client.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    client.flush();
    let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
    let (_, body) = read_message(packet.data()).unwrap();
    let (event, _) = split_client_event(&body[2..]).unwrap();
    assert_eq!(event, b"aircraft_lock_on:done");
    Ok(())
}
