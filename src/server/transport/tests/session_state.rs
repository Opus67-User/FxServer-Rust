use super::*;
use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};
use std::fs;

async fn probe<F: Future<Output = Result<()>>>(
    lua: &str,
    exercise: impl FnOnce(SocketAddr, String) -> F,
) -> Result<Option<String>> {
    let local = Ipv4Addr::LOCALHOST;
    let sessions = Sessions::new(2);
    let token = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let resource = root.join("session_probe");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(resource.join("probe.lua"), lua)?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("session_probe".to_owned());
    let state = StartupState::new(&config);
    let mut sync = OneSync::for_test_with_state(2, false, state.clone());
    let world = sync.create_script_world();
    let capacity = crate::server::QUEUE_CAPACITY;
    let (incoming, mut events) = mpsc::channel(capacity);
    let (send, outgoing) = mpsc::channel(capacity);
    let (_commands, commands) = mpsc::channel(1);
    let (output, _output) = mpsc::channel(1);
    let mut runtime = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(send),
        Some(world),
    )?;
    let (ready, address) = tokio::sync::oneshot::channel();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let network = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let socket = UdpSocket::bind((local, 0)).await.unwrap();
                ready.send(socket.local_addr().unwrap()).unwrap();
                let transport = Transport::new(sessions)
                    .with_onesync(Some(sync))
                    .with_script_events(Some(GameEvents {
                        incoming,
                        outgoing,
                        state,
                    }))
                    .run(socket, Discovery::new("OneSync", "", "", "2".into(), 0));
                tokio::select! {
                    result = transport => result.unwrap(),
                    _ = stopped => {}
                }
            });
    });
    let address = address.await?;
    let result = tokio::select! {
        result = exercise(address, token) => result,
        _ = runtime.run(commands, output, &mut events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    };
    let _ = stop.send(());
    network.join().unwrap();
    result?;
    Ok(fs::read_to_string(resource.join("result.txt")).ok())
}

fn go(client: &mut Host<StdUdpSocket>, peer: PeerID) {
    let packet = message(SERVER_EVENT, &[b"\x09\x00probe:go\x00\x90"]);
    client.peer_mut(peer).send(GAME_CHANNEL, &packet).unwrap();
    client.flush();
}

#[tokio::test]
async fn player_dropped_still_reads_the_players_state_and_bucket() -> Result<()> {
    let result = probe(
        r#"
RegisterNetEvent('probe:go', function()
    Player(source).state:set('job', 'police', true)
    SetPlayerRoutingBucket(source, 7)
    TriggerClientEvent('probe:set', source, Player(source).state.job, GetPlayerRoutingBucket(source))
end)
AddEventHandler('playerDropped', function()
    local text = tostring(Player(source).state.job) .. ' ' .. GetPlayerRoutingBucket(source)
    SaveResourceFile(GetCurrentResourceName(), 'result.txt', text, -1)
end)
"#,
        async |address, token| {
            let (mut client, peer) = connect_client(address, &token, 42).await;
            next_kind(&mut client, HANDSHAKE).await;
            go(&mut client, peer);
            let (_, body) = next_probe_event(&mut client).await;
            assert_eq!(
                rmp_serde::from_slice::<(String, i32)>(&body)?,
                ("police".into(), 7)
            );
            let quit = message("msgIQuit", &[b"bye\0"]);
            client.peer_mut(peer).send(GAME_CHANNEL, &quit)?;
            client.flush();
            tokio::time::sleep(Duration::from_millis(800)).await;
            Ok(())
        },
    )
    .await?;
    assert_eq!(result.as_deref(), Some("police 7"));
    Ok(())
}

#[tokio::test]
async fn strict_lockdown_reaches_the_client() -> Result<()> {
    probe(
        "SetRoutingBucketEntityLockdownMode(0, 'strict')",
        async |address, token| {
            let (mut client, _) = connect_client(address, &token, 42).await;
            next_kind(&mut client, HANDSHAKE).await;
            let mut modes = Vec::new();
            for _ in 0..3 {
                let (_, packet) = next_kind(&mut client, packet_type("msgFrame")).await;
                modes.push(packet.data()[8]);
            }
            assert!(modes.contains(&1), "lockdown bytes in msgFrame: {modes:?}");
            Ok(())
        },
    )
    .await?;
    Ok(())
}
