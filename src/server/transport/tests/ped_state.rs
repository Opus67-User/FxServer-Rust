use super::{
    ped_probe::{
        Fields, connect_stock, create_player, player_object, query, run_rust_probe, sync_player,
    },
    *,
};

const EXPECTED: &str = include_str!("../../../../tests/fixtures/ped-state-flags/expected.log");

fn game_state(width: usize, action: bool, cuffed: Option<bool>, stealth: bool) -> Fields {
    let mut fields = vec![(15, 0), (1, 0), (6, 0), (1, 0), (4, 0), (2, 0), (1, 0)];
    fields.extend([(1, 0), (1, u64::from(cuffed.is_some()))]);
    if let Some(cuffed) = cuffed {
        fields.extend([(width, 0), (1, u64::from(cuffed)), (4, 0)]);
    }
    fields.extend([(1, 0), (1, u64::from(action)), (1, u64::from(stealth))]);
    if action || stealth {
        fields.push((32, 0));
    }
    fields.push((2, 0));
    fields
}

fn movement_group(stealth: bool, strafing: bool, ragdoll: bool) -> Fields {
    vec![
        (32, 0),
        (1, 0),
        (3, 0),
        (5, 0),
        (32, 0),
        (1, 0),
        (1, u64::from(stealth)),
        (1, u64::from(strafing)),
        (1, u64::from(ragdoll)),
        (2, 0),
    ]
}

const EVENTS: [&[u8]; 2] = [b"ped_state:query\0", b"ped_state:receipt\0"];

async fn drive_ped_flags(
    mut client: Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    check_invalid: bool,
) -> Result<Vec<String>> {
    let object = player_object(&mut client).await?;
    let mut rows = Vec::new();
    if check_invalid {
        rows.extend(query(&mut client, peer, "invalid", EVENTS).await?);
    }
    rows.extend(query(&mut client, peer, "preclone", EVENTS).await?);
    create_player(&mut client, peer, width, object).await?;
    rows.extend(query(&mut client, peer, "created", EVENTS).await?);

    for (stage, game, movement) in [
        (
            "stealth",
            Some(game_state(width, false, None, false)),
            Some(movement_group(true, false, false)),
        ),
        (
            "strafe-action",
            Some(game_state(width, true, None, false)),
            Some(movement_group(false, true, false)),
        ),
        (
            "cuff-ragdoll",
            Some(game_state(width, false, Some(true), true)),
            Some(movement_group(false, false, true)),
        ),
        ("movement-default", None, Some(vec![(32, 0), (1, 1)])),
        (
            "reset",
            Some(game_state(width, false, Some(false), false)),
            None,
        ),
    ] {
        sync_player(&mut client, peer, object, width, game, movement).await?;
        rows.extend(query(&mut client, peer, stage, EVENTS).await?);
    }
    Ok(rows)
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock FXServer with the ped state fixture"]
async fn drives_stock_ped_state_flags() -> Result<()> {
    let (client, peer, width) = connect_stock("FX_PED_STATE_ADDRESS").await?;
    let rows = drive_ped_flags(client, peer, width, true).await?;
    for row in &rows {
        println!("{row}");
    }
    assert_eq!(rows, EXPECTED.lines().collect::<Vec<_>>());
    Ok(())
}

#[tokio::test]
async fn exposes_ped_state_flags_through_clone_updates() -> Result<()> {
    let expected: Vec<_> = EXPECTED
        .lines()
        .filter(|row| !row.starts_with("PED-STATE|invalid|"))
        .collect();
    for width in [13, 16] {
        assert_eq!(
            run_rust_probe(
                width,
                "tests/fixtures/ped-state-flags",
                "ped_state_probe",
                |client, peer, width| drive_ped_flags(client, peer, width, false)
            )
            .await?,
            expected,
            "{width}-bit clone IDs"
        );
    }
    Ok(())
}
