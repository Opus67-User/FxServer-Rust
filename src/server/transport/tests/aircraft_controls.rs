use super::{
    heli_health::{append_clone_payload, connect_aircraft_comparison_peer},
    *,
};

#[tokio::test]
#[ignore = "requires an isolated loopback OneSync aircraft controls fixture"]
async fn drives_aircraft_controls_comparison_peer() -> Result<()> {
    let address = std::env::var("FX_AIRCRAFT_CONTROLS_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?);
    let (mut client, peer, extended_ids) = connect_aircraft_comparison_peer(address, guid).await?;
    client
        .peer_mut(peer)
        .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
    client.flush();
    let (_, grant) = next_kind(&mut client, packet_type("msgObjectIds")).await;
    let (_, ranges) = read_message(grant.data()).unwrap();
    let heli = u16::from_le_bytes(ranges[2..4].try_into().unwrap()) + 1;
    let plane = heli + 1;
    let id_width = if extended_ids { 16 } else { 13 };

    let mut player_payload = vec![(id_width, 5), (5, 0b11001), (14, 0)];
    let mut player_record = vec![
        (3, 1),
        (16, 13),
        (id_width, (plane + 1).into()),
        (32, 0),
        (4, 11),
    ];
    append_clone_payload(&mut player_record, &mut player_payload);
    send_transform_test_clones(&mut client, peer, &player_record);
    next_kind(&mut client, packet_type("msgPackedAcks")).await;

    let mut heli_create = aircraft_creation(id_width, "buzzard");
    heli_create.extend([(id_width, 1), (1, 1), (8, 0)]);
    let mut plane_create = aircraft_creation(id_width, "lazer");
    plane_create.extend([
        (2, 0b10),
        (6, 0),
        (1, 1),
        (id_width, 24),
        (3, 5),
        (21, 0),
        (7, 0),
    ]);
    for (id, net_type, mut payload) in [(heli, 4, heli_create), (plane, 9, plane_create)] {
        let mut record = vec![
            (3, 1),
            (16, 14),
            (id_width, id.into()),
            (32, 0),
            (4, net_type),
        ];
        append_clone_payload(&mut record, &mut payload);
        send_transform_test_clones(&mut client, peer, &record);
        next_kind(&mut client, packet_type("msgPackedAcks")).await;
    }
    observe_aircraft_controls(&mut client, peer, heli, "heli_created").await?;
    observe_aircraft_controls(&mut client, peer, plane, "plane_created").await?;

    let heli_with_gear = vec![
        (3, 0b001),
        (5, 0),
        (1, 1),
        (3, 0),
        (1, 1),
        (id_width, 58),
        (8, 0x80 | 42),
        (8, 127),
        (8, 0xff),
        (8, 200),
        (2, 0b01),
        (3, 6),
        (1, 1),
        (9, 0x100 | 73),
        (9, 182),
        (2, 0),
    ];
    let heli_without_gear = vec![
        (3, 0b001),
        (5, 0),
        (1, 1),
        (3, 0),
        (1, 1),
        (id_width, 37),
        (8, 35),
        (8, 0x80 | 96),
        (8, 0),
        (8, 255),
        (5, 0b10000),
    ];
    let plane_updated = vec![
        (3, 0b010),
        (6, 0),
        (1, 1),
        (id_width, 24),
        (3, 2),
        (21, 0),
        (1, 1),
        (5, 0),
        (1, 1),
        (3, 0),
        (1, 1),
        (id_width, 51),
        (8, 10),
        (8, 20),
        (8, 30),
        (8, 128),
        (2, 0b01),
        (8, 0x80 | 20),
        (1, 1),
        (8, 150),
    ];
    let plane_nozzle_reset = vec![
        (3, 0b001),
        (5, 0),
        (1, 1),
        (3, 0),
        (1, 1),
        (id_width, 35),
        (32, 0),
        (3, 0),
    ];
    for (id, phase, mut payload) in [
        (heli, "heli_with_gear", heli_with_gear),
        (heli, "heli_without_gear", heli_without_gear),
        (plane, "plane_updated", plane_updated),
        (plane, "plane_nozzle_reset", plane_nozzle_reset),
    ] {
        let mut record = vec![(3, 2), (16, 14), (id_width, id.into())];
        append_clone_payload(&mut record, &mut payload);
        send_transform_test_clones(&mut client, peer, &record);
        next_kind(&mut client, packet_type("msgPackedAcks")).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        observe_aircraft_controls(&mut client, peer, id, phase).await?;
    }
    Ok(())
}

pub(super) fn aircraft_creation(id_width: usize, model: &str) -> Vec<(usize, u64)> {
    vec![
        (id_width, 110),
        (32, rage_hash(model.bytes()).into()),
        (4, 7),
        (16, 0),
        (1, 0),
        (19, 1000),
        (3, 0),
        (32, 0),
        (3, 0),
    ]
}

async fn observe_aircraft_controls(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object_id: u16,
    phase: &str,
) -> Result<()> {
    let name = b"aircraft_controls:probe\0";
    let args = rmp_serde::to_vec(&(object_id, phase))?;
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
    assert_eq!(
        split_client_event(&body[2..]).unwrap().0,
        b"aircraft_controls:done"
    );
    Ok(())
}
