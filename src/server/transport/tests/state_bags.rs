use super::*;

#[tokio::test]
async fn applies_admitted_v2_state_bag_writes_through_lua_and_replicates_them() -> Result<()> {
    for big in [false, true] {
        check_player_bag_delivery(big).await?;
    }
    Ok(())
}

async fn check_player_bag_delivery(big: bool) -> Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
        server::ScriptWorld,
    };
    use std::fs;

    let local = Ipv4Addr::LOCALHOST;
    let socket = UdpSocket::bind((local, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(1);
    let token = sessions
        .admit(local.into(), 42, "First".into())
        .map_err(anyhow::Error::msg)?;
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (_command_tx, commands) = mpsc::channel(1);
    let (output_tx, _output_rx) = mpsc::channel(1);
    let world = ScriptWorld::default();
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("state_bag_probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
local function report(label)
    return function(bag, key, value, slot, replicated)
        TriggerClientEvent("probe:" .. label, 1, bag, key, value, slot, replicated, GetStateBagValue(bag, key))
    end
end

AddStateBagChangeHandler("key", nil, report("key"))
AddStateBagChangeHandler("key", "player:2", report("wrong-bag"))
AddStateBagChangeHandler("wrong-key", "player:1", report("wrong-key"))
AddStateBagChangeHandler(nil, "player:1", report("bag"))
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("state_bag_probe".to_owned());
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        StartupState::new(&config),
        Some(sessions.clone()),
        Some(server_events),
        Some(world.clone()),
    )?;
    let mut onesync = OneSync::for_test(1);
    if big {
        onesync.enable_big_for_test();
    }
    let source_slot = if big { 2048_u16 } else { 128 };
    onesync.set_script_world(world.clone());
    let transport = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: StartupState::new(&config),
            }))
            .run(socket, Discovery::new("OneSync", "", "", "1".to_owned(), 0)),
    );
    let exercise = async {
        let (mut client, peer) = connect_client(address, &token, 42).await;
        next_kind(&mut client, HANDSHAKE).await;
        for (kind, body) in [
            (
                state_bag_ingress::LEGACY,
                &b"\x00\x09player:1\0\x00\x04key\0\xc3"[..],
            ),
            (state_bag_ingress::V2, &b"\x06\x00global\x03\x00key\xc3"[..]),
            (
                state_bag_ingress::V2,
                &b"\x08\x00player:2\x03\x00key\xc3"[..],
            ),
            (
                state_bag_ingress::V2,
                &b"\x08\x00player:1\x03\x00key\xc1"[..],
            ),
            (
                state_bag_ingress::V2,
                &b"\x08\x00player:1\x03\x00key\xc4\x03a\0b"[..],
            ),
        ] {
            client
                .peer_mut(peer)
                .send(DATA_CHANNEL, &message(kind, &[body]))?;
        }
        client.flush();
        let (event, payload) = next_probe_event(&mut client).await;
        assert_eq!(event, b"probe:key");
        let (event, bag_payload) = next_probe_event(&mut client).await;
        assert_eq!(event, b"probe:bag");
        assert_eq!(bag_payload, payload);
        let fields: (String, String, String, u16, bool, Option<String>) =
            rmp_serde::from_slice(&payload)?;
        assert_eq!(
            fields,
            (
                "player:1".into(),
                "key".into(),
                "a\0b".into(),
                source_slot,
                true,
                None
            )
        );
        if big {
            let (channel, packet) =
                next_kind(&mut client, packet_type(state_bag_ingress::LEGACY)).await;
            assert_eq!(channel, DATA_CHANNEL);
            assert_eq!(
                read_message(packet.data()).unwrap().1,
                b"\x00\x09player:1\0\x00\x04key\0\xc4\x03a\0b"
            );
        } else {
            let update = next_kind(&mut client, packet_type(state_bag_ingress::LEGACY));
            assert!(
                tokio::time::timeout(Duration::from_millis(150), update)
                    .await
                    .is_err()
            );
        }
        assert_eq!(world.state_bag_value(b"global", b"key"), None);
        assert_eq!(world.state_bag_value(b"player:2", b"key"), None);

        client.peer_mut(peer).send(
            DATA_CHANNEL,
            &message(state_bag_ingress::V2, &[b"\x08\x00player:1\x03\x00key\xc0"]),
        )?;
        client.flush();
        let (event, payload) = next_probe_event(&mut client).await;
        assert_eq!(event, b"probe:key");
        let (event, bag_payload) = next_probe_event(&mut client).await;
        assert_eq!(event, b"probe:bag");
        assert_eq!(bag_payload, payload);
        let fields: (String, String, Option<String>, u16, bool, String) =
            rmp_serde::from_slice(&payload)?;
        assert_eq!(
            fields,
            (
                "player:1".into(),
                "key".into(),
                None,
                source_slot,
                true,
                "a\0b".into()
            )
        );
        if big {
            let (_, packet) = next_kind(&mut client, packet_type(state_bag_ingress::LEGACY)).await;
            assert_eq!(
                read_message(packet.data()).unwrap().1,
                b"\x00\x09player:1\0\x00\x04key\0\xc0"
            );
        } else {
            let update = next_kind(&mut client, packet_type(state_bag_ingress::LEGACY));
            assert!(
                tokio::time::timeout(Duration::from_millis(150), update)
                    .await
                    .is_err()
            );
        }
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = exercise => result?,
        _ = scripts.run(&config, commands, output_tx, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}
