use super::*;

fn client_archive_hash(scripts: &crate::scripting::ScriptRuntime) -> String {
    let packages = scripts.client_packages();
    let (_, hash) = packages.download_with_hash("hud", "resource.rpf").unwrap();
    hash.unwrap().to_owned()
}

#[tokio::test]
async fn announces_restarts_to_every_connected_client_after_publishing_new_files() -> Result<()> {
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};
    use std::fs;

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    for (name, extra) in [
        ("hud", "client_script 'client.lua'"),
        ("private", "server_only 'yes'"),
    ] {
        fs::create_dir_all(root.join(name))?;
        fs::write(
            root.join(name).join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\n{extra}\n"),
        )?;
    }
    let client_file = root.join("hud/client.lua");
    fs::write(&client_file, "print('old')")?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.local_game = true;
    config.start_resources = vec!["hud".into(), "private".into()];
    let mut scripts = ScriptRuntime::start(&ResourceCatalog::discover(&root)?, &config)?;
    let started = scripts.take_client_changes();
    assert_eq!(started.len(), 1);
    assert!(started[0].started && started[0].name == "hud");
    let before = client_archive_hash(&scripts);
    fs::write(&client_file, "print('new')")?;

    let local = Ipv4Addr::LOCALHOST;
    let socket = UdpSocket::bind((local, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(2);
    let tokens = [42, 43].map(|id| {
        sessions
            .admit(local.into(), id, format!("Guest {id}"))
            .unwrap()
    });
    let (send, changes) = mpsc::unbounded_channel();
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .with_resource_changes(changes)
            .run(socket, Discovery::new("Restart", "", "", "2".into(), 0)),
    );
    let (mut first, _) = connect_client(address, &tokens[0], 42).await;
    next_kind(&mut first, HANDSHAKE).await;
    let (mut second, _) = connect_client(address, &tokens[1], 43).await;
    next_kind(&mut second, HANDSHAKE).await;
    let (commands, receiver) = mpsc::channel(4);
    for line in ["ensure hud", "ensure private"] {
        assert!(
            commands
                .send(CommandRequest::Terminal(line.into()))
                .await
                .is_ok()
        );
    }
    let (_incoming, mut events) = mpsc::channel(1);
    let (_requests, http) = mpsc::channel(1);
    let mut published = before.clone();
    let exercise = async {
        for client in [&mut first, &mut second] {
            let mut received = Vec::new();
            while received.len() < 2 {
                let (channel, packet) = next_packet(client).await;
                let (kind, body) = read_message(packet.data()).unwrap();
                for name in ["msgResStop", "msgResStart"] {
                    if kind == packet_type(name) {
                        assert_eq!((channel, body), (GAME_CHANNEL, b"hud".as_slice()));
                        received.push(name);
                    }
                }
            }
            assert_eq!(received, ["msgResStop", "msgResStart"]);
        }
    };
    tokio::select! {
        reason = scripts.run(receiver, mpsc::channel(1).0, &mut events, http, |scripts| {
            published = client_archive_hash(scripts);
            for change in scripts.take_client_changes() {
                assert_ne!(published, before);
                assert!(send.send(change).is_ok());
            }
        }) => anyhow::bail!("script loop stopped: {reason}"),
        () = exercise => {}
    }
    assert_ne!(published, before);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn player_rpc_does_not_follow_a_reused_legacy_id() -> Result<()> {
    use crate::server::script_events::{IncomingEvent, PlayerRpcOperation, ServerEvent};

    let local = Ipv4Addr::LOCALHOST;
    let socket = UdpSocket::bind((local, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(1);
    let (incoming, mut events) = mpsc::channel(8);
    let (send, outgoing) = mpsc::channel(8);
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: StartupState::new(&crate::config::ServerConfig::default()),
            }))
            .run(socket, Discovery::new("RPC", "", "", "1".into(), 0)),
    );
    let sessions = &sessions;
    let join = |guid| async move {
        let token = sessions
            .admit(local.into(), guid, format!("Guest {guid}"))
            .unwrap();
        let (mut client, peer) = connect_client(address, &token, guid).await;
        next_kind(&mut client, HANDSHAKE).await;
        (client, peer, sessions.connected_snapshot(1).unwrap())
    };
    let (mut first, peer, retired) = join(42).await;
    first
        .peer_mut(peer)
        .send(GAME_CHANNEL, &message("msgIQuit", &[]))?;
    first.flush();
    tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(event) = events.recv().await {
            if matches!(event, IncomingEvent::PlayerDropped(_)) {
                return;
            }
        }
    })
    .await?;
    assert_eq!(retired.id(), None);
    let (mut replacement, replacement_peer, current) = join(43).await;
    for (target, resource) in [(retired, 11), (current, 22)] {
        send.send(ServerEvent::PlayerRpc {
            target,
            resource,
            operation: PlayerRpcOperation::Invincible(1),
        })
        .await
        .expect("running transport");
    }
    let (_, packet) = next_kind(&mut replacement, packet_type("msgRpcNative")).await;
    let (_, payload) = read_message(packet.data()).unwrap();
    assert_eq!(payload, PlayerRpcOperation::Invincible(1).encode(22, 1));
    replacement.peer_mut(replacement_peer).disconnect_now(0);
    replacement.flush();
    let drop = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(IncomingEvent::PlayerDropped(drop)) = events.recv().await {
                return drop;
            }
        }
    })
    .await?;
    assert!(
        drop.reason
            .starts_with("Server->client connection timed out. Last seen "),
        "{}",
        drop.reason
    );
    assert_eq!((drop.resource, drop.code), ("__cfx_internal:server", 5));
    task.abort();
    Ok(())
}

#[tokio::test]
async fn disconnects_only_the_peer_exceeding_the_resource_event_byte_burst() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(2);
    let token = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let other_token = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let (mut client, peer) = connect_client(server_address, &token, 42).await;
    next_kind(&mut client, HANDSHAKE).await;
    let (mut other, _) = connect_client(server_address, &other_token, 43).await;
    next_kind(&mut other, HANDSHAKE).await;
    assert_eq!(sessions.connected_count(), 2);

    let name = b"probe:size\0";
    let payload = vec![0_u8; crate::server::script_events::MAX_EVENT_PAYLOAD];
    client
        .peer_mut(peer)
        .send(
            GAME_CHANNEL,
            &message(
                SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &payload],
            ),
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while sessions.connected_count() == 2 {
            client.service().unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(sessions.connected_count(), 1);
    task.abort();
}

#[tokio::test]
async fn serves_player_commands_and_resource_events_between_two_enet_clients() -> Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;
    use tokio::sync::mpsc;

    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let token_one = sessions
        .admit(local.into(), 42, "First".into())
        .map_err(anyhow::Error::msg)?;
    let token_two = sessions
        .admit(local.into(), 43, "Second".into())
        .map_err(anyhow::Error::msg)?;
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (command_tx, commands) = mpsc::channel(1);
    let (output_tx, output_rx) = mpsc::channel(1);

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("network_probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
AddEventHandler('probe:private', function()
    TriggerClientEvent('probe:unexpected', -1)
end)

RegisterCommand('probe_command', function(source, args)
    print(('command from %d: %s'):format(source, args[1]))
end, false)

RegisterNetEvent('probe:receive')
AddEventHandler('probe:receive', function(...)
    local text, absent, value, trailing = ...
    if type(text) == 'table' then
        assert(not pcall(text))
        return
    end
    assert(source == 1 and select('#', ...) == 3)
    assert(text == 'a\0b' and absent == nil and trailing == nil and value.ready == true)
    local requesting = source
    Wait(0)
    TriggerClientEvent('probe:target', 2, requesting, text, value.ready)
    TriggerClientEvent('probe:broadcast', -1, requesting)
end)

RegisterNetEvent('probe:latent', function(blob, absent, number)
    assert(source == 1 and blob == string.rep('a\0b', 1500) and absent == nil and number == 71)
    TriggerLatentClientEvent('probe:latent-return', 2, '1000000', blob, absent, number)
end)

RegisterNetEvent('probe:attempt-latent', function()
    Citizen.InvokeNative(0x70B35890, 'probe:latent-broadcast', '-1', '\145\1', 2, 0)
    TriggerClientEvent('probe:latent-barrier', source)
end)
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("network_probe".to_owned());
    let state = StartupState::new(&config);
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        None,
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: state.clone(),
            }))
            .with_commands(command_tx, output_rx)
            .run(server, Discovery::new("OneSync", "", "", "2".to_owned(), 0)),
    );

    let exercise = async {
        let (mut first, first_peer) = connect_client(address, &token_one, 42).await;
        next_kind(&mut first, HANDSHAKE).await;
        let (mut second, second_peer) = connect_client(address, &token_two, 43).await;
        next_kind(&mut second, HANDSHAKE).await;

        let command = b"probe_command \"two words\"";
        first.peer_mut(first_peer).send(
            GAME_CHANNEL,
            &message(
                "msgServerCommand",
                &[&(command.len() as u16).to_le_bytes(), command, &[0; 4]],
            ),
        )?;
        first.flush();
        let (event, payload) = next_probe_event(&mut first).await;
        assert_eq!(event, b"__cfx_internal:serverPrint");
        let (text,): (String,) = rmp_serde::from_slice(&payload)?;
        assert_eq!(text, "command from 1: two words\n");

        let args = b"\x94\xa3a\0b\xc0\x81\xa5ready\xc3\xc0";
        for (event, payload) in [
            (b"probe:private\0".as_slice(), b"\x90".as_slice()),
            (b"probe:receive\0".as_slice(), b"\x91\xd4\x0a\0".as_slice()),
            (b"probe:receive\0".as_slice(), args.as_slice()),
        ] {
            first.peer_mut(first_peer).send(
                GAME_CHANNEL,
                &message(
                    SERVER_EVENT,
                    &[&(event.len() as u16).to_le_bytes(), event, payload],
                ),
            )?;
        }
        first.flush();

        let first_event = next_probe_event(&mut first).await;
        assert_eq!(first_event, (b"probe:broadcast".to_vec(), vec![0x91, 1]));
        let target_event = next_probe_event(&mut second).await;
        assert_eq!(
            target_event,
            (b"probe:target".to_vec(), b"\x93\x01\xa3a\0b\xc3".to_vec())
        );
        let second_event = next_probe_event(&mut second).await;
        assert_eq!(second_event, first_event);

        let name = b"probe:latent\0";
        let blob = "a\0b".repeat(1500);
        let arguments = (blob.as_str(), None::<bool>, 71_u8);
        let payload = rmp_serde::to_vec(&arguments)?;
        let encoded: Vec<_> = (name.len() as u16)
            .to_le_bytes()
            .into_iter()
            .chain(name.iter().chain(&payload).copied())
            .collect();
        let pieces = encoded.chunks(2047).collect::<Vec<_>>();
        let id = 81;
        let count = pieces.len() as u16;
        let latent_kind = packet_type(LatentVersion::V2.message());
        for index in [2, 2, 0, 1, 1] {
            let packet = latent_datagram(id, index, count, pieces[index as usize]);
            first.peer_mut(first_peer).send(GAME_CHANNEL, &packet)?;
            first.flush();
            let (channel, ack) = next_kind(&mut first, latent_kind).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert_eq!(ack.data(), latent_datagram(id, index, count, &[]).data());
        }

        let mut outbound = vec![None; pieces.len()];
        let mut outgoing_id = None;
        while outbound.iter().any(Option::is_none) {
            let (channel, response) = next_kind(&mut second, latent_kind).await;
            assert_eq!(channel, DATA_CHANNEL);
            let response = response.data();
            let event_id = u64::from_le_bytes(response[4..12].try_into()?);
            assert_eq!(*outgoing_id.get_or_insert(event_id), event_id);
            let index = u16::from_le_bytes(response[12..14].try_into()?);
            assert_eq!(u16::from_le_bytes(response[14..16].try_into()?), count);
            outbound[index as usize] = Some(response[16..].to_vec());
            if index + 1 != count {
                second
                    .peer_mut(second_peer)
                    .send(GAME_CHANNEL, &latent_datagram(event_id, index, count, &[]))?;
                second.flush();
            }
        }
        let outbound: Vec<_> = outbound.into_iter().flatten().flatten().collect();
        let reply_name = b"probe:latent-return";
        assert_eq!(
            usize::from(u16::from_le_bytes(outbound[..2].try_into()?)),
            reply_name.len()
        );
        assert_eq!(&outbound[2..2 + reply_name.len()], reply_name);
        let reply: (String, Option<bool>, u8) =
            rmp_serde::from_slice(&outbound[2 + reply_name.len()..])?;
        assert_eq!(reply, (blob, None, 71));

        second
            .peer_mut(second_peer)
            .send(GAME_CHANNEL, &message("msgIQuit", &[]))?;
        second.flush();
        tokio::time::timeout(Duration::from_secs(3), async {
            while sessions.has_player(2) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        let replacement_token = sessions
            .admit(local.into(), 44, "Replacement".into())
            .map_err(anyhow::Error::msg)?;
        let (mut replacement, replacement_peer) =
            connect_client(address, &replacement_token, 44).await;
        let (_, handshake) = next_kind(&mut replacement, HANDSHAKE).await;
        assert!(handshake.data()[4..].starts_with(b" 3 -1 -1 127 "));
        assert!(
            tokio::time::timeout(
                Duration::from_millis(300),
                next_kind(&mut replacement, latent_kind)
            )
            .await
            .is_err()
        );

        StartupState::write(&state).set_convar(b"sv_enableNetEventReassembly", b"false");
        let ask = b"probe:attempt-latent\0";
        let ask_packet = message(
            SERVER_EVENT,
            &[&(ask.len() as u16).to_le_bytes(), ask, b"\x90"],
        );
        first
            .peer_mut(first_peer)
            .send(GAME_CHANNEL, &latent_datagram(90, 0, 1, b"\x01\0a\x90"))?;
        first.peer_mut(first_peer).send(GAME_CHANNEL, &ask_packet)?;
        first.flush();
        assert_eq!(
            next_probe_event(&mut first).await,
            (b"probe:latent-barrier".to_vec(), b"\x90".to_vec())
        );
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut first, latent_kind)
            )
            .await
            .is_err()
        );
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                next_kind(&mut replacement, latent_kind)
            )
            .await
            .is_err()
        );

        StartupState::write(&state).set_convar(b"sv_enableNetEventReassembly", b"true");
        first.peer_mut(first_peer).send(GAME_CHANNEL, &ask_packet)?;
        first.flush();
        let (_, first_broadcast) = next_kind(&mut first, latent_kind).await;
        let (_, second_broadcast) = next_kind(&mut replacement, latent_kind).await;
        assert_eq!(first_broadcast.data(), second_broadcast.data());
        let broadcast = first_broadcast.data();
        let name = b"probe:latent-broadcast";
        assert_eq!(broadcast[16..18], (name.len() as u16).to_le_bytes());
        assert_eq!(&broadcast[18..18 + name.len()], name);
        assert_eq!(&broadcast[18 + name.len()..], b"\x91\x01");
        let broadcast_id = u64::from_le_bytes(broadcast[4..12].try_into()?);
        for (client, peer) in [
            (&mut first, first_peer),
            (&mut replacement, replacement_peer),
        ] {
            client
                .peer_mut(peer)
                .send(GAME_CHANNEL, &latent_datagram(broadcast_id, 0, 1, &[]))?;
            client.flush();
        }
        Ok::<(), anyhow::Error>(())
    };

    tokio::select! {
        result = exercise => result?,
        _ = scripts.run(commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}
