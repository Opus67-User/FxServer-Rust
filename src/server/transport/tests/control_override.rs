use super::{
    remote_scene::{ScenePeer, packed_bits, scene_notice},
    *,
};
use anyhow::ensure;

const CAPTURE: &str = include_str!("../../../../tests/fixtures/entity-control-override/stock.log");

async fn configure(requester: &mut ScenePeer, stage: &str, object: u16) -> Result<String> {
    let name = b"control_override:config\0";
    let args = rmp_serde::to_vec(&(stage, object))?;
    requester.host.peer_mut(requester.peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    requester.host.flush();
    let (row,): (String,) = rmp_serde::from_slice(
        &scene_notice(&mut requester.host, b"control_override:receipt").await,
    )?;
    assert!(row.starts_with(&format!("CONTROL-OVERRIDE|lua-{stage}|")));
    Ok(row)
}

async fn request(
    requester: &mut ScenePeer,
    recipient: &mut ScenePeer,
    stage: &str,
    event_id: u16,
    object: u16,
    expected: bool,
) -> Result<String> {
    let recipient_id = recipient.player.to_le_bytes();
    let bits = object << (16 - requester.width);
    let packet = game_datagram(
        &[1, recipient_id[0], recipient_id[1]],
        "REQUEST_CONTROL_EVENT",
        event_id,
        false,
        &bits.to_be_bytes(),
    );
    requester
        .host
        .peer_mut(requester.peer)
        .send(DATA_CHANNEL, &packet)?;
    requester.host.flush();
    let relay = tokio::time::timeout(
        Duration::from_millis(if expected { 2000 } else { 250 }),
        next_kind(&mut recipient.host, packet_type(GAME_EVENT_MESSAGE)),
    )
    .await;
    assert_eq!(
        relay.is_ok(),
        expected,
        "request-control forwarding after {stage}"
    );
    if let Ok((_, relay)) = relay {
        assert_eq!(&relay.data()[4..6], &requester.player.to_le_bytes());
        assert_eq!(&relay.data()[6..], &packet.data()[7..]);
    }
    Ok(format!("CONTROL-OVERRIDE|wire-{stage}|{expected}"))
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust request-control fixture"]
async fn drives_control_override_comparison() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_CONTROL_OVERRIDE_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let mut requester = ScenePeer::connect(address, guid).await?;
    let mut owner = ScenePeer::connect(address, guid + 1).await?;
    let width = requester.width;
    assert_eq!(width, owner.width);
    let player = owner.object;
    let automobile = player + 1;
    let other = automobile + 1;
    let mut rows = vec![configure(&mut requester, "zero", 0).await?];
    for peer in [&mut requester, &mut owner] {
        peer.add_clone(peer.object, 11, &[(width, 5), (5, 0b11001), (14, 0)])
            .await;
    }
    for car in [automobile, other] {
        owner
            .add_clone(
                car,
                0,
                &[
                    (width, 110),
                    (32, rage_hash("adder".bytes()).into()),
                    (4, 7),
                    (16, 0),
                    (1, 0),
                    (19, 1000),
                    (3, 0),
                    (32, 0),
                    (3, 0),
                    (width, 1),
                    (1, 1),
                    (8, 0),
                ],
            )
            .await;
    }
    for peer in [&mut requester, &mut owner] {
        next_kind(&mut peer.host, packet_type("msgPackedClones")).await;
    }
    for (index, (stage, subject, target, expected)) in [
        ("filter-all", automobile, automobile, false),
        ("allow-named", automobile, automobile, true),
        ("allow-named-other", automobile, other, false),
        ("omitted-hash", automobile, automobile, false),
        ("allow-named", automobile, automobile, true),
        ("omitted-named", automobile, automobile, false),
        ("allow-hash", automobile, automobile, true),
        ("clear-nil", automobile, automobile, false),
        ("allow-named", automobile, automobile, true),
        ("clear-byte", automobile, automobile, false),
        ("allow-named", player, player, false),
        ("allow-named", automobile, automobile, true),
        ("move-bucket", automobile, automobile, false),
        ("reset-bucket", automobile, automobile, true),
        ("filter-player", automobile, other, true),
        ("strict", automobile, other, false),
        ("strict-override", automobile, automobile, true),
        ("inactive", automobile, other, true),
        ("filter-settled", automobile, other, false),
        ("settled-override", automobile, automobile, true),
        ("filter-off", automobile, other, true),
    ]
    .into_iter()
    .enumerate()
    {
        if !matches!(
            stage,
            "allow-named-other" | "strict-override" | "settled-override"
        ) {
            rows.push(configure(&mut requester, stage, subject).await?);
        }
        if stage == "reset-bucket" {
            let deadline = Instant::now() + Duration::from_millis(300);
            while Instant::now() < deadline {
                requester.host.service()?;
                owner.host.service()?;
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        rows.push(
            request(
                &mut requester,
                &mut owner,
                stage,
                index as u16,
                target,
                expected,
            )
            .await?,
        );
    }
    println!("CONTROL-OVERRIDE|width|{width}");
    for row in &rows {
        println!("{row}");
    }
    assert_eq!(rows, CAPTURE.lines().collect::<Vec<_>>());
    Ok(())
}

async fn acknowledge_player(peer: &mut ScenePeer, object: u16) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, frame) = next_kind(&mut peer.host, packet_type("msgPackedClones")).await;
            let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384)?;
            if read_bits(&bits, 67, 3) != 1 {
                continue;
            }
            assert_eq!(read_bits(&bits, 70, peer.width), u64::from(object));
            let uniqifier = read_bits(&bits, 70 + peer.width + 16 + 4 + 32, 16);
            assert_eq!(uniqifier, 14);
            let ack = packed_bits(&[(3, 1), (peer.width, object.into()), (16, uniqifier), (3, 7)]);
            let payload = lz4_flex::block::compress(&ack);
            let length = u16::try_from(payload.len() + 4)?.to_le_bytes();
            let route = message(
                "msgRoute",
                &[
                    &u16::MAX.to_le_bytes(),
                    &length,
                    &packet_type("netacks").to_le_bytes(),
                    &payload,
                ],
            );
            let frame_id = u64::from_le_bytes(frame.data()[4..12].try_into()?) >> 8;
            let connection = peer.host.peer_mut(peer.peer);
            connection.send(DATA_CHANNEL, &route)?;
            connection.send(
                DATA_CHANNEL,
                &message("gameStateAck", &[&frame_id.to_le_bytes(), &[0, 0]]),
            )?;
            peer.host.flush();
            return Ok(());
        }
    })
    .await?
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust game-event policy fixture"]
async fn drives_game_event_policy_comparison() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_GAME_EVENT_POLICY_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let mut sender = ScenePeer::connect(address, guid).await?;
    let mut receiver = ScenePeer::connect(address, guid + 1).await?;
    for peer in [&mut sender, &mut receiver] {
        peer.add_clone(peer.object, 11, &[(peer.width, 5), (5, 0b11001), (14, 0)])
            .await;
    }
    if std::env::var("FX_GAME_EVENT_POLICY_ARQ").as_deref() == Ok("1") {
        acknowledge_player(&mut receiver, sender.object).await?;
        acknowledge_player(&mut sender, receiver.object).await?;
    } else {
        for peer in [&mut sender, &mut receiver] {
            next_kind(&mut peer.host, packet_type("msgPackedClones")).await;
        }
    }
    let receiver_id = receiver.player.to_le_bytes();
    let config_event = b"game_event_policy:set\0";
    for (index, (name, stage, expected)) in [
        ("NETWORK_PLAY_SOUND_EVENT", "default", true),
        ("SCRIPT_ENTITY_STATE_CHANGE_EVENT", "default", true),
        ("NETWORK_PLAY_SOUND_EVENT", "off", false),
        ("SCRIPT_ENTITY_STATE_CHANGE_EVENT", "off", false),
        ("NETWORK_PLAY_SOUND_EVENT", "on", true),
        ("SCRIPT_ENTITY_STATE_CHANGE_EVENT", "on", true),
        ("NETWORK_PLAY_SOUND_EVENT", "block", false),
        ("SCRIPT_ENTITY_STATE_CHANGE_EVENT", "block", true),
        ("NETWORK_PLAY_SOUND_EVENT", "unblock", true),
    ]
    .into_iter()
    .enumerate()
    {
        let args = rmp_serde::to_vec(&(stage,))?;
        sender.host.peer_mut(sender.peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[
                    &(config_event.len() as u16).to_le_bytes(),
                    config_event,
                    &args,
                ],
            ),
        )?;
        sender.host.flush();
        let (ack,): (String,) = rmp_serde::from_slice(
            &scene_notice(&mut sender.host, b"game_event_policy:settled").await,
        )?;
        assert_eq!(ack, stage);
        let packet = game_datagram(
            &[1, receiver_id[0], receiver_id[1]],
            name,
            index as u16,
            false,
            &[],
        );
        sender
            .host
            .peer_mut(sender.peer)
            .send(DATA_CHANNEL, &packet)?;
        sender.host.flush();
        let relay = tokio::time::timeout(
            Duration::from_millis(if expected { 2000 } else { 350 }),
            next_kind(&mut receiver.host, packet_type(GAME_EVENT_MESSAGE)),
        )
        .await;
        println!("GAME-EVENT-POLICY|{name}|{stage}|{}", relay.is_ok());
        assert_eq!(relay.is_ok(), expected, "{name} {stage}");
        if let Ok((_, relay)) = relay {
            assert_eq!(&relay.data()[4..6], &sender.player.to_le_bytes());
            assert_eq!(&relay.data()[6..], &packet.data()[7..]);
        }
    }
    for immediately in [false, true] {
        let payload = packed_bits(&[
            (sender.width, u64::from(sender.object)),
            (1, u64::from(immediately)),
        ]);
        let packet = game_datagram(
            &[1, receiver_id[0], receiver_id[1]],
            "NETWORK_CLEAR_PED_TASKS_EVENT",
            20 + u16::from(immediately),
            false,
            &payload,
        );
        sender
            .host
            .peer_mut(sender.peer)
            .send(DATA_CHANNEL, &packet)?;
        sender.host.flush();
        let (source, ped, immediate): (String, u16, bool) = rmp_serde::from_slice(
            &scene_notice(&mut sender.host, b"game_event_policy:clear").await,
        )?;
        assert_eq!(
            (source, ped, immediate),
            (sender.player.to_string(), sender.object, immediately)
        );
        let relay = tokio::time::timeout(
            Duration::from_millis(if immediately { 350 } else { 2000 }),
            next_kind(&mut receiver.host, packet_type(GAME_EVENT_MESSAGE)),
        )
        .await;
        println!(
            "GAME-EVENT-POLICY|clear-ped-tasks|{immediately}|{}",
            relay.is_ok()
        );
        assert_eq!(relay.is_ok(), !immediately);
        if let Ok((_, relay)) = relay {
            assert_eq!(&relay.data()[4..6], &sender.player.to_le_bytes());
            assert_eq!(&relay.data()[6..], &packet.data()[7..]);
        }
    }
    let mut cases = Vec::new();
    for (reply, cancel) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut fields = vec![
            (19, 12345),
            (19, (1 << 18) + 54321),
            (19, 222222),
            (32, 0xffff_fffe),
            (sender.width, 4097),
            (32, 23),
            (32, 56),
            (1, 1),
            (1, 0),
            (1, 1),
            (1, u64::from(cancel)),
        ];
        if cancel {
            fields.extend([(32, 88), (32, 33), (32, 0x8000_0000)]);
        }
        let payload = if reply {
            packed_bits(&[(1, u64::from(cancel))])
        } else {
            packed_bits(&fields)
        };
        cases.push((
            "RESPAWN_PLAYER_PED_EVENT",
            "respawn",
            reply,
            cancel,
            payload,
        ));
    }
    for cancel in [false, true] {
        let task = packed_bits(&[(16, 49153), (10, if cancel { 1023 } else { 42 })]);
        cases.push(("GIVE_PED_SCRIPTED_TASK_EVENT", "task", false, cancel, task));
        let flag = u64::from(cancel);
        let mut fields = vec![
            (32, 0xabcdef01),
            (32, 50),
            (19, 12345),
            (19, (1 << 18) + 54321),
            (19, 222222),
            (19, 3),
            (19, (1 << 18) + 7),
            (19, 201900),
            (10, 512),
            (3, 5),
            (1, flag),
        ];
        if cancel {
            fields.extend([
                (sender.width, 4097),
                (1, 1),
                (32, 0xffff_fffe),
                (1, 1),
                (8, 63),
                (8, 90),
                (8, 1),
                (1, 1),
                (8, 200),
            ]);
        } else {
            fields.push((3, 0));
        }
        cases.push((
            "NETWORK_PTFX_EVENT",
            "ptfx",
            false,
            cancel,
            packed_bits(&fields),
        ));
    }
    let id = sender.width;
    let ped = (id, 4111);
    let hash = (32, 0xfedc_ba98);
    cases.extend([
        (
            "GIVE_WEAPON_EVENT",
            "give",
            false,
            false,
            packed_bits(&[ped, hash, (16, 0x8005), (1, 1)]),
        ),
        (
            "REMOVE_WEAPON_EVENT",
            "remove",
            false,
            false,
            packed_bits(&[ped, hash]),
        ),
        (
            "REMOVE_ALL_WEAPONS_EVENT",
            "remove-all",
            false,
            true,
            packed_bits(&[ped]),
        ),
        (
            "WEAPON_DAMAGE_EVENT",
            "reply",
            true,
            true,
            packed_bits(&[(14, 111), (32, 12345), (1, 1)]),
        ),
        (
            "WEAPON_DAMAGE_EVENT",
            "vehicle",
            false,
            false,
            packed_bits(&[
                (2, 1),
                hash,
                (4, 13),
                (25, 0x1020304),
                (1, 1),
                (32, 13),
                (16, 34),
                (32, 56),
                (17, 65537),
                (1, 1),
                (5, 7),
                (1, 0),
                ped,
                (id, 24),
                (16, 333),
                (16, 0x8234),
                (16, 22),
                (1, 1),
                (4, 7),
                (4, 9),
                (2, 3),
                (16, 111),
                (16, 222),
                (16, 333),
            ]),
        ),
        (
            "WEAPON_DAMAGE_EVENT",
            "ped",
            false,
            false,
            packed_bits(&[
                (2, 3),
                hash,
                (4, 0),
                (25, 17),
                (3, 0),
                (32, 77),
                (1, 1),
                (1, 0),
                (11, 43),
                (5, 9),
                (2, 0),
            ]),
        ),
        (
            "FIRE_EVENT",
            "fire",
            false,
            true,
            packed_bits(&[
                (3, 1),
                (4, 5),
                (1, 1),
                ped,
                (1, 1),
                (19, 32),
                (19, 42),
                (19, 52),
                (19, 62),
                (19, 72),
                (19, 82),
                (id, 213),
                (1, 1),
                (5, 17),
                (16, 400),
                (16, 500),
                (1, 1),
                hash,
                (16, 456),
            ]),
        ),
        (
            "EXPLOSION_EVENT",
            "explosion",
            false,
            false,
            packed_bits(&[
                (16, 33),
                ped,
                (id, 22),
                (id, 44),
                (8, 0x83),
                (8, 123),
                (22, 100),
                (22, 200),
                (22, 300),
                (1, 1),
                (16, 567),
                (8, 63),
                (7, 0b1010110),
                (id, 122),
                (16, 100),
                (16, 200),
                (16, 300),
                (2, 3),
                hash,
                (31, 1234),
                (31, 2345),
                (31, 3456),
                (32, 99),
                (1, 1),
                (16, 333),
                (8, 1),
            ]),
        ),
        (
            "START_PROJECTILE_EVENT",
            "projectile",
            false,
            false,
            packed_bits(&[
                ped,
                hash,
                (32, 88),
                (32, 400),
                (32, 500),
                (32, 600),
                (id, 99),
                (16, 123),
                (16, 456),
                (16, 789),
                (5, 8),
                (8, 11),
                (4, 15),
                (7, 55),
                (16, 4),
                (16, 5),
                (16, 6),
                (2, 3),
                (18, 77),
                (32, 123),
                (1, 1),
                (id, 100),
                (id, 112),
                (1, 1),
                (27, 0),
                (16, 0x1234),
            ]),
        ),
    ]);
    for (label, ammo) in [
        ("give-zero", 0),
        ("give-positive", 32767),
        ("give-negative-zero", 0x8000),
    ] {
        cases.push((
            "GIVE_WEAPON_EVENT",
            label,
            false,
            false,
            packed_bits(&[(id, 17), (32, 34), (16, ammo), (1, 0)]),
        ));
    }
    for (label, kind) in [
        ("object", 0),
        ("vehicle-basic", 1),
        ("component", 2),
        ("ped-explicit", 3),
    ] {
        let mut fields = vec![
            (2, kind),
            (32, 23),
            (4, 2),
            (25, 1),
            (1, u64::from(kind == 3)),
        ];
        if kind == 3 {
            fields.extend([(32, 123), (16, 456), (32, 789)]);
        }
        fields.extend([(1, 0), (1, 1), (16, 23), (16, 0x8010), (16, 45)]);
        if kind == 3 {
            fields.extend([(32, 887), (1, 0), ped, (1, 1), (16, 54321)]);
        } else {
            fields.extend([(id, 123), ped]);
        }
        if kind < 2 {
            fields.extend([(16, 11), (16, 22), (16, 33)]);
        }
        if kind == 1 {
            fields.push((1, 0));
        }
        if kind >= 2 {
            fields.push((5, 25));
        }
        fields.push((2, 0));
        cases.push((
            "WEAPON_DAMAGE_EVENT",
            label,
            false,
            false,
            packed_bits(&fields),
        ));
    }
    cases.push((
        "WEAPON_DAMAGE_EVENT",
        "reply-empty",
        true,
        true,
        packed_bits(&[(14, 0), (32, 0), (1, 0)]),
    ));
    for (label, count) in [("fire-none", 0), ("fire-ground", 1), ("fire-limit", 7)] {
        let mut fields = vec![(3, count)];
        for i in 0..count {
            fields.extend([
                (4, i),
                (2, 0),
                (19, 23),
                (19, 33),
                (19, 44),
                (id, 15),
                (6, 3),
                (16, 0),
                (16, 0),
                (1, 0),
                (16, 100 + i),
            ]);
        }
        cases.push(("FIRE_EVENT", label, false, true, packed_bits(&fields)));
    }
    cases.push((
        "START_PROJECTILE_EVENT",
        "projectile-basic",
        false,
        false,
        packed_bits(&[
            ped,
            (32, 33),
            hash,
            (32, 0),
            (32, 0),
            (32, 0),
            (id, 100),
            (48, 0),
            (17, 0),
            (3, 0),
            (id, 10),
            (id, 20),
            (1, 0),
            (16, 45),
        ]),
    ));
    cases.push((
        "EXPLOSION_EVENT",
        "explosion-basic",
        false,
        false,
        packed_bits(&[
            (16, 45),
            ped,
            (id, 23),
            (id, 56),
            (8, 5),
            (8, 0),
            (22, 300),
            (22, 400),
            (22, 500),
            (1, 0),
            (16, 345),
            (8, 0),
            (7, 0),
            (id, 12),
            (48, 0),
            (2, 0),
            (32, 567),
            (32, 765),
            (1, 0),
        ]),
    ));
    for flags in 1_u64..15 {
        let attached = flags & 8 != 0;
        let mut fields = vec![
            hash,
            (32, 50),
            (19, 12345),
            (19, 0x40000),
            (19, 222222),
            (19, 3),
            (19, 0x40007),
            (19, 201900),
            (10, 1023),
            (3, 7),
            (1, u64::from(attached)),
        ];
        if attached {
            fields.push(ped);
        }
        fields.push((1, (flags >> 2) & 1));
        if flags & 4 != 0 {
            fields.push((32, 0x80000000));
        }
        fields.push((1, (flags >> 1) & 1));
        if flags & 2 != 0 {
            fields.extend([(8, 0), (8, 128), (8, 255)]);
        }
        fields.push((1, flags & 1));
        if flags & 1 != 0 {
            fields.push((8, if attached { 255 } else { 0 }));
        }
        cases.push((
            "NETWORK_PTFX_EVENT",
            "ptfx-mixed",
            false,
            attached,
            packed_bits(&fields),
        ));
    }
    for flags in 0_u64..8 {
        if flags == 5 {
            continue;
        }
        let cancel = flags & 1 != 0;
        let mut fields = vec![
            (19, 0x40000),
            (19, 0x7ffff),
            (19, 0x7ffff),
            hash,
            ped,
            (32, 0),
            (32, 0x80000000),
            (3, flags),
            (1, u64::from(cancel)),
        ];
        if cancel {
            fields.extend([(32, 0), hash, (32, 1)]);
        }
        cases.push((
            "RESPAWN_PLAYER_PED_EVENT",
            "respawn",
            false,
            cancel,
            packed_bits(&fields),
        ));
    }
    for (entity, task) in [(0, 0), (65535, 1022)] {
        cases.push((
            "GIVE_PED_SCRIPTED_TASK_EVENT",
            "task-edge",
            false,
            false,
            packed_bits(&[(16, entity), (10, task)]),
        ));
    }
    for (index, (name, label, reply, cancel, payload)) in cases.into_iter().enumerate() {
        let single = [1, receiver_id[0], receiver_id[1]];
        let repeated = [
            3,
            receiver_id[0],
            receiver_id[1],
            77,
            0,
            receiver_id[0],
            receiver_id[1],
        ];
        let destinations: &[u8] = if label == "ped" { &repeated } else { &single };
        let packet = game_datagram(destinations, name, 30 + index as u16, reply, &payload);
        sender
            .host
            .peer_mut(sender.peer)
            .send(DATA_CHANNEL, &packet)?;
        sender.host.flush();
        let (source, values): (String, String) = rmp_serde::from_slice(
            &scene_notice(
                &mut sender.host,
                if label == "respawn" {
                    b"game_event_policy:respawn"
                } else {
                    b"game_event_policy:extra"
                },
            )
            .await,
        )?;
        assert_eq!(source, sender.player.to_string());
        let relay = tokio::time::timeout(
            Duration::from_millis(if cancel { 350 } else { 2000 }),
            next_kind(&mut receiver.host, packet_type(GAME_EVENT_MESSAGE)),
        )
        .await;
        let values = if label == "ped" {
            let expected = format!(
                "hitGlobalId={},hitGlobalIds={{1={}}}",
                receiver.object, receiver.object
            );
            assert!(values.contains(&expected), "{values}");
            values.replace(
                &expected,
                "hitGlobalId=recipient,hitGlobalIds={1=recipient}",
            )
        } else {
            values
        };
        println!(
            "GAME-EVENT-POLICY|{label}|{reply}|{values}|{}",
            relay.is_ok()
        );
        assert_eq!(relay.is_ok(), !cancel);
        if let Ok((_, relay)) = relay {
            assert_eq!(&relay.data()[4..6], &sender.player.to_le_bytes());
            assert_eq!(&relay.data()[6..], &packet.data()[4 + destinations.len()..]);
        }
    }
    for (index, &name) in crate::server::onesync::GameEvent::RELAY_ONLY
        .iter()
        .chain(&["BLOW_UP_VEHICLE_EVENT", "REQUEST_PHONE_EXPLOSION_EVENT"])
        .enumerate()
    {
        let expected = !matches!(
            name,
            "BLOW_UP_VEHICLE_EVENT" | "REQUEST_PHONE_EXPLOSION_EVENT"
        );
        let packet = game_datagram(
            &[1, receiver_id[0], receiver_id[1]],
            name,
            100 + index as u16,
            false,
            &[0x41, 0x52, 0x63],
        );
        sender
            .host
            .peer_mut(sender.peer)
            .send(DATA_CHANNEL, &packet)?;
        sender.host.flush();
        let relay = tokio::time::timeout(
            Duration::from_millis(if expected { 2000 } else { 350 }),
            next_kind(&mut receiver.host, packet_type(GAME_EVENT_MESSAGE)),
        )
        .await;
        println!("GAME-EVENT-POLICY|{name}|relay|{}", relay.is_ok());
        assert_eq!(relay.is_ok(), expected, "{name}");
        if let Ok((_, relay)) = relay {
            assert_eq!(&relay.data()[4..6], &sender.player.to_le_bytes());
            assert_eq!(&relay.data()[6..], &packet.data()[7..]);
        }
    }
    Ok(())
}
