use super::{
    replication::{send, spawn_behind_wall, walled_map},
    *,
};
use crate::{
    config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime,
    server::sessions::PlayerIdentity,
};

#[tokio::test]
async fn a_script_runs_a_decoy_test_and_only_the_server_reports_its_result() -> Result<()> {
    let root = walled_map()?;
    let probe = root.path().join("decoy_probe");
    std::fs::create_dir(&probe)?;
    std::fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        probe.join("server.lua"),
        r#"
RegisterNetEvent('probe:sync', function() TriggerClientEvent('probe:synced', source) end)
local function started(...)
    local result = ...
    return result ~= false and result ~= 0
end
RegisterNetEvent('probe:run', function()
    local outside = vector3(0.0, 0.0, 9000.0)
    local hash, explicit = 0xd1a8989d, Citizen.ReturnResultAnyway()
    TriggerClientEvent('probe:started', source,
        started(SetPlayerDecoy(9, 300000)),
        started(SetPlayerDecoy(2, 3600001)),
        started(SetPlayerDecoy(2, 300000, outside.x, outside.y, outside.z)),
        started(SetPlayerDecoy(2, 300000, 0, 0, 9000)),
        started(Citizen.InvokeNative(hash, '2', 300000, outside, explicit)),
        started(SetPlayerDecoy(2, 0)),
        started(SetPlayerDecoy(2, 300000, 0, 0, 0, false)),
        started(SetPlayerDecoy(2, 300000, 0, 0, 0, true, false, 'fly')),
        started(Citizen.InvokeNative(hash, '2', 300000, 0, 0, 0, false, true, '', explicit)),
        started(SetPlayerDecoy(2, 300000, 0, 0, 0, nil, false, 'walk, rollLeft')),
        started(SetPlayerDecoy(2, 300000)))
end)
RegisterNetEvent('probe:stop', function()
    TriggerClientEvent('probe:stopped', source, started(SetPlayerDecoy(2, 0)))
end)
RegisterNetEvent('playerShotDecoy', function(player, shot)
    TriggerClientEvent('probe:shot', 1, player, source, shot.hit, shot.distance, shot.random)
end)
RegisterNetEvent('playerDecoyResult', function(player, result)
    TriggerClientEvent('probe:result', 1, player, source, result.rounds, result.looked,
        result.controlRounds, result.controlLooked, result.shots, result.suspicious,
        result.finished, #GetPlayers(), result.prefired, result.controlPrefired)
end)
"#,
    )?;
    let mut sync = OneSync::for_test(2);
    sync.enable_fog_for_test(root.path())?;
    sync.enable_big_for_test();
    let world = sync.create_script_world();
    let state = sync.test_state();
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let admit = |guid: u64, license: &str| {
        let identity = PlayerIdentity {
            identifiers: [format!("license:{license}")].into(),
            tokens: Default::default(),
            commerce: Default::default(),
        };
        let reservation = sessions
            .reserve_connecting(local.into(), false, guid, license.into(), identity.clone())
            .map_err(anyhow::Error::msg)?;
        sessions
            .admit_with_source(
                local.into(),
                guid,
                license.into(),
                identity,
                Some(&reservation),
                None,
            )
            .map_err(anyhow::Error::msg)
    };
    let tokens = [admit(42, "aa")?, admit(43, "bb")?];
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (_console, commands) = mpsc::channel(1);
    let (output, _outputs) = mpsc::channel(1);
    let mut config = ServerConfig::default();
    config.server_root = root.path().to_path_buf();
    config.start_resources.push("decoy_probe".into());
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(root.path())?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        Some(world.clone()),
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(sync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state,
            }))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let exercise = async {
        let (mut admin, admin_peer) = connect_client(address, &tokens[0], 42).await;
        next_kind(&mut admin, HANDSHAKE).await;
        let (mut suspect, suspect_peer) = connect_client(address, &tokens[1], 43).await;
        next_kind(&mut suspect, HANDSHAKE).await;
        for (client, peer, object, x) in [
            (&mut admin, admin_peer, 1, 512),
            (&mut suspect, suspect_peer, 5, 513),
        ] {
            next_kind(client, packet_type("msgObjectIds")).await;
            spawn_behind_wall(client, peer, object, x);
            next_kind(client, packet_type("msgPackedAcks")).await;
        }
        send(&mut admin, admin_peer, b"probe:run\0", &[0x90])?;
        let (name, payload) = next_probe_event(&mut admin).await;
        assert_eq!(name, b"probe:started");
        assert_eq!(
            rmp_serde::from_slice::<Vec<bool>>(&payload)?,
            [
                false, false, false, false, false, false, false, false, false, true, false
            ]
        );

        let forged = rmp_serde::to_vec(&("1", [0u8; 1]))?;
        send(&mut suspect, suspect_peer, b"playerDecoyResult\0", &forged)?;
        send(&mut suspect, suspect_peer, b"playerShotDecoy\0", &forged)?;
        send(&mut suspect, suspect_peer, b"probe:sync\0", &[0x90])?;
        assert_eq!(next_probe_event(&mut suspect).await.0, b"probe:synced");
        world.tell_decoy_shot(2, 21.5, true);
        world.tell_decoy_shot(2, 21.5, true);
        let (name, payload) = next_probe_event(&mut admin).await;
        assert_eq!(name, b"probe:shot");
        assert_eq!(
            rmp_serde::from_slice::<(String, String, bool, f32, bool)>(&payload)?,
            ("2".into(), String::new(), true, 21.5, false)
        );
        send(&mut admin, admin_peer, b"probe:stop\0", &[0x90])?;
        let (name, payload) = next_probe_event(&mut admin).await;
        assert_eq!(name, b"probe:stopped");
        assert_eq!(rmp_serde::from_slice::<Vec<bool>>(&payload)?, [true]);
        let (name, payload) = next_probe_event(&mut admin).await;
        assert_eq!(name, b"probe:result");
        type Fields = (
            String,
            String,
            u32,
            u32,
            u32,
            u32,
            u32,
            bool,
            bool,
            u32,
            u32,
            u32,
        );
        assert_eq!(
            rmp_serde::from_slice::<Fields>(&payload)?,
            (
                "2".into(),
                String::new(),
                0,
                0,
                0,
                0,
                0,
                false,
                false,
                2,
                0,
                0,
            )
        );
        assert_eq!(sessions.connected_count(), 2);
        assert!(sessions.player_name(3).is_none());
        assert_ne!(sessions.reserve_decoy_id(), 3);
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(12), exercise) => result??,
        _ = scripts.run(commands, output, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}
