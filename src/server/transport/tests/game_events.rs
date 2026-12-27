use super::*;

#[tokio::test]
async fn dispatches_cancellable_game_events_to_lua_before_forwarding() -> Result<()> {
    use crate::{
        config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime,
        server::ScriptWorld,
    };
    use lz4_flex::block::{compress, decompress};
    use std::fs;

    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(3);
    let tokens = (1..=3)
        .map(|guid| sessions.admit(local.into(), guid, format!("Client {guid}")))
        .collect::<Result<Vec<_>, _>>()
        .map_err(anyhow::Error::msg)?;
    let world = ScriptWorld::default();
    let mut onesync = OneSync::for_test(3);
    onesync.set_script_world(world.clone());
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (_command_tx, commands) = mpsc::channel(1);
    let (output_tx, _output_rx) = mpsc::channel(1);
    let directory = tempfile::tempdir()?;
    let probe = directory.path().join("game_event_probe");
    fs::create_dir(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
AddEventHandler('vehicleComponentControlEvent', function(sender, data)
    assert(sender == '1' and source == '')
    assert(data.vehicleGlobalId == 153 and data.pedGlobalId == 284)
    if data.componentIndex == 7 then
        assert(not data.request and not data.componentIsSeat and data.pedInSeat == 0)
        CancelEvent()
    else
        assert(data.componentIndex == 4 and data.request and data.componentIsSeat and data.pedInSeat == 456)
    end
    TriggerClientEvent('probe:request', 1, data.componentIndex)
end)

AddEventHandler('vehicleComponentControlReply', function(sender, data)
    assert(sender == '2' and source == '')
    assert(data.isGranted and data.componentIsSeat and data.pedGlobalId == 284)
    TriggerClientEvent('probe:reply', 2, data.pedGlobalId)
end)
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("game_event_probe".into());
    let state = StartupState::new(&config);
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(directory.path())?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        Some(world.clone()),
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: state.clone(),
            }))
            .run(server, Discovery::new("OneSync", "", "", "3".into(), 0)),
    );

    let exercise = async {
        let (mut first, first_peer) = connect_client(address, &tokens[0], 1).await;
        let (mut second, second_peer) = connect_client(address, &tokens[1], 2).await;
        let (mut third, _) = connect_client(address, &tokens[2], 3).await;
        for client in [&mut first, &mut second, &mut third] {
            next_kind(client, HANDSHAKE).await;
        }
        world.set_player_bucket(3, 5);
        for (client, peer, slot) in [(&mut first, first_peer, 0), (&mut second, second_peer, 1)] {
            let mut records = [
                160, 0, 0, 6, 88, 0, 0, 0, 4, 128, 7, 0, 4, 0, 0, 0, 2, 192, 16, 0, 185, 0, 3, 128,
            ];
            records[11] = slot;
            let mut net_clones = packet_type("netclones").to_le_bytes().to_vec();
            net_clones.extend(compress(&records));
            let packet = message(
                "msgRoute",
                &[
                    &u16::MAX.to_le_bytes(),
                    &(net_clones.len() as u16).to_le_bytes(),
                    &net_clones,
                ],
            );
            client.peer_mut(peer).send(DATA_CHANNEL, &packet)?;
            client.flush();
        }
        for client in [&mut first, &mut second] {
            loop {
                let (_, packet) = next_kind(client, packet_type("msgPackedClones")).await;
                let records = decompress(&packet.data()[12..], 16_384)?;
                if (records[8] >> 2) & 7 == 1 {
                    break;
                }
            }
        }

        let game_kind = packet_type(GAME_EVENT_MESSAGE);
        let targets = &[3, 2, 0, 2, 0, 3, 0];
        let vehicle_kind = "VEHICLE_COMPONENT_CONTROL_EVENT";
        let denied = game_datagram(targets, vehicle_kind, 70, false, &[4, 200, 71, 14, 0]);
        first.peer_mut(first_peer).send(DATA_CHANNEL, &denied)?;
        first.flush();
        assert_eq!(
            next_probe_event(&mut first).await,
            (b"probe:request".to_vec(), b"\x91\x07".to_vec())
        );
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut second, game_kind)
            )
            .await
            .is_err()
        );

        let allowed = game_datagram(targets, vehicle_kind, 71, false, &[4, 200, 71, 9, 135, 32]);
        first.peer_mut(first_peer).send(DATA_CHANNEL, &allowed)?;
        first.flush();
        assert_eq!(
            next_probe_event(&mut first).await,
            (b"probe:request".to_vec(), b"\x91\x04".to_vec())
        );
        let (channel, forwarded) = next_kind(&mut second, game_kind).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(&forwarded.data()[4..6], &1_u16.to_le_bytes());
        assert_eq!(&forwarded.data()[6..], &allowed.data()[11..]);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut second, game_kind)
            )
            .await
            .is_err()
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(100), next_kind(&mut third, game_kind))
                .await
                .is_err()
        );

        let reply = game_datagram(&[1, 1, 0], vehicle_kind, 71, true, &[194, 56]);
        second.peer_mut(second_peer).send(DATA_CHANNEL, &reply)?;
        second.flush();
        let (name, args) = next_probe_event(&mut second).await;
        assert_eq!(name, b"probe:reply");
        assert_eq!(rmp_serde::from_slice::<(u16,)>(&args)?, (284,));
        let (_, forwarded) = next_kind(&mut first, game_kind).await;
        assert_eq!(&forwarded.data()[4..6], &2_u16.to_le_bytes());
        assert_eq!(&forwarded.data()[6..], &reply.data()[7..]);

        let sound = game_datagram(&[1, 2, 0], "NETWORK_PLAY_SOUND_EVENT", 72, false, &[]);
        StartupState::write(&state).set_convar(b"sv_enableNetworkedSounds", b"false");
        first.peer_mut(first_peer).send(DATA_CHANNEL, &sound)?;
        first.flush();
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut second, game_kind)
            )
            .await
            .is_err()
        );
        StartupState::write(&state).set_convar(b"sv_enableNetworkedSounds", b"true");
        first.peer_mut(first_peer).send(DATA_CHANNEL, &sound)?;
        first.flush();
        let (_, forwarded) = next_kind(&mut second, game_kind).await;
        assert_eq!(&forwarded.data()[6..], &sound.data()[7..]);
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(8), exercise) => result??,
        _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}

#[tokio::test]
async fn redm_scripts_can_cancel_an_explosion_before_other_players_get_it() -> Result<()> {
    use crate::{
        config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime,
        server::onesync::redm_player_packet,
    };
    use std::fs;

    let directory = tempfile::tempdir()?;
    let probe = directory.path().join("redm_event_probe");
    fs::create_dir(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'common'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
AddEventHandler('explosionEvent', function(sender, data)
    assert(sender == '1' and data.posZ == -1700)
    if data.f218 == 1 then
        CancelEvent()
    end
    TriggerClientEvent('probe:explosion', 1, data.f218)
end)
"#,
    )?;
    let mut config: ServerConfig = toml::from_str("[convars]\ngamename = 'rdr3'")?;
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("redm_event_probe".into());
    let state = StartupState::new(&config);

    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let tokens = (1..=2)
        .map(|guid| sessions.admit(local.into(), guid, format!("Client {guid}")))
        .collect::<Result<Vec<_>, _>>()
        .map_err(anyhow::Error::msg)?;
    let mut onesync = OneSync::for_test_with_state(2, false, state.clone());
    onesync.enable_big_for_test();
    let world = onesync.create_script_world();
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (_command_tx, commands) = mpsc::channel(1);
    let (output_tx, _output_rx) = mpsc::channel(1);
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(directory.path())?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        Some(world),
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state,
            }))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );

    let exercise = async {
        let (mut first, first_peer) = connect_client(address, &tokens[0], 1).await;
        let (_, response) = next_kind(&mut first, HANDSHAKE).await;
        assert!(
            read_message(response.data())
                .unwrap()
                .1
                .starts_with(b" 1 -1 -1 16 ")
        );
        let (mut second, second_peer) = connect_client(address, &tokens[1], 2).await;
        next_kind(&mut second, HANDSHAKE).await;
        for (client, peer) in [(&mut first, first_peer), (&mut second, second_peer)] {
            let (_, grant) = next_kind(client, packet_type("msgObjectIds")).await;
            let (_, grant) = read_message(grant.data()).unwrap();
            let clone = redm_player_packet(u16::from_le_bytes([grant[2], grant[3]]) + 1);
            let packet = message(
                "msgRoute",
                &[
                    &u16::MAX.to_le_bytes(),
                    &(clone.len() as u16).to_le_bytes(),
                    &clone,
                ],
            );
            client.peer_mut(peer).send(DATA_CHANNEL, &packet)?;
            client.flush();
        }
        loop {
            let (_, packet) = next_kind(&mut second, packet_type("msgNetEvent")).await;
            if packet.data().windows(8).any(|name| name == b"Client 1") {
                assert_slot_event(&packet, b"onPlayerJoining\0", 1, "Client 1", 30);
                break;
            }
        }

        let kind = packet_type(GAME_EVENT_MESSAGE);
        for (id, forwarded) in [(1, false), (2, true)] {
            let mut data = [0; 64];
            data[1] = id;
            let explosion = game_datagram(&[1, 2, 0], "EXPLOSION_EVENT", id.into(), false, &data);
            first.peer_mut(first_peer).send(DATA_CHANNEL, &explosion)?;
            first.flush();
            assert_eq!(
                next_probe_event(&mut first).await,
                (b"probe:explosion".to_vec(), vec![0x91, id])
            );
            let received =
                tokio::time::timeout(Duration::from_millis(200), next_kind(&mut second, kind))
                    .await;
            assert_eq!(received.is_ok(), forwarded);
            if let Ok((_, packet)) = received {
                assert_eq!(&packet.data()[4..6], &1_u16.to_le_bytes());
                assert_eq!(&packet.data()[6..], &explosion.data()[7..]);
            }
        }
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(8), exercise) => result??,
        _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}
