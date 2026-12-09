use super::{
    ped_probe::{
        Fields, connect_stock, create_player, player_object, query, run_rust_probe, sync_player,
    },
    *,
};

const EXPECTED: &str =
    include_str!("../../../../tests/fixtures/ped-equipment-queries/expected.log");
const EVENTS: [&[u8]; 2] = [b"ped_equipment:query\0", b"ped_equipment:receipt\0"];

fn game_state(width: usize, weapon: Option<u32>, flashlight: bool) -> Fields {
    let armed = u64::from(weapon.is_some());
    let mut fields = vec![(15, 0), (1, armed)];
    if let Some(weapon) = weapon {
        fields.extend([(32, u64::from(weapon)), (3, 3)]);
    }
    fields.extend([(6, 0), (1, armed)]);
    if weapon.is_some() {
        fields.extend([
            (5, 5),
            (4, 1),
            (32, 0xff),
            (1, 1),
            (5, 6),
            (2, 1),
            (32, 0x444),
        ]);
    } else {
        fields.push((6, 0));
    }
    fields.extend([(1, 0), (1, armed)]);
    if weapon.is_some() {
        fields.push((1, 1));
    }
    fields.push((1, armed));
    if weapon.is_some() {
        fields.extend([(width, 7), (5, 0)]);
    }
    fields.extend([(1, u64::from(flashlight)), (4, 0)]);
    fields
}

async fn drive_ped_equipment(
    mut client: Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
) -> Result<Vec<String>> {
    let object = player_object(&mut client).await?;
    let mut rows = query(&mut client, peer, "preclone", EVENTS).await?;
    create_player(&mut client, peer, width, object).await?;
    rows.extend(query(&mut client, peer, "created", EVENTS).await?);
    for (stage, game, movement) in [
        (
            "equipped",
            Some(game_state(width, Some(0xbfe256d4), true)),
            None,
        ),
        ("movement-only", None, Some(vec![(32, 0), (1, 1)])),
        (
            "switched",
            Some(game_state(width, Some(0x1b06d571), false)),
            None,
        ),
        ("reset", Some(game_state(width, None, false)), None),
    ] {
        sync_player(&mut client, peer, object, width, game, movement).await?;
        rows.extend(query(&mut client, peer, stage, EVENTS).await?);
    }
    Ok(rows)
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock FXServer with the ped equipment fixture"]
async fn drives_stock_ped_equipment_queries() -> Result<()> {
    let (client, peer, width) = connect_stock("FX_PED_EQUIPMENT_ADDRESS").await?;
    let rows = drive_ped_equipment(client, peer, width).await?;
    for row in &rows {
        println!("{row}");
    }
    assert_eq!(rows, EXPECTED.lines().collect::<Vec<_>>());
    Ok(())
}

#[tokio::test]
async fn exposes_ped_equipment_through_clone_updates() -> Result<()> {
    let expected: Vec<_> = EXPECTED.lines().collect();
    for width in [13, 16] {
        let rows = run_rust_probe(
            width,
            "tests/fixtures/ped-equipment-queries",
            "ped_equipment_probe",
            drive_ped_equipment,
        )
        .await?;
        assert_eq!(rows, expected, "{width}-bit clone IDs");
    }
    Ok(())
}
