use super::*;
use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};
use std::fs;

#[derive(Clone, Copy)]
enum Input {
    Resource,
    Bulk,
    Latent,
    StateBag,
}

impl Input {
    fn packet(self, player: u8, value: u8) -> Packet {
        let name = b"probe:burst";
        match self {
            Self::Bulk => message(pistol::SERVER_EVENT, &[b"\x0b\x00probe:many\x00\x90"]),
            Self::Resource => message(
                pistol::SERVER_EVENT,
                &[
                    &((name.len() + 1) as u16).to_le_bytes(),
                    name,
                    &[0, 0x91, value],
                ],
            ),
            Self::Latent => {
                latent_datagram(value.into(), 0, 1, &outgoing_payload(name, &[0x91, value]))
            }
            Self::StateBag => message(
                state_bag_ingress::V2,
                &[
                    b"\x08\x00player:",
                    &[b'0' + player],
                    b"\x02\x00k",
                    &[b'0' + value, value],
                ],
            ),
        }
    }
}

async fn expect_report(
    client: &mut Host<StdUdpSocket>,
    source: u8,
    value: u8,
    count: u8,
) -> Result<()> {
    let (name, data) = next_probe_event(client).await;
    assert_eq!(name, b"probe:delivered");
    let report: (u8, u8, u8) = rmp_serde::from_slice(&data)?;
    assert_eq!(report, (source, value, count));
    Ok(())
}

async fn check_burst(input: Input) -> Result<()> {
    let local = Ipv4Addr::LOCALHOST;
    let socket = UdpSocket::bind((local, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("burst");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
local accepted = 0
RegisterNetEvent('probe:many', function()
    if tonumber(source) == 1 then accepted = accepted + 1 end
end)
AddEventHandler('playerDropped', function(reason)
    if accepted > 0 then TriggerClientEvent('probe:total', 2, accepted, reason) end
end)
local count = 0
local function report(player, value)
    count = count + 1
    TriggerClientEvent('probe:delivered', 2, player, value, count)
end
RegisterNetEvent('probe:burst', function(value)
    report(source, value)
end)
AddStateBagChangeHandler(nil, nil, function(bag, key, value)
    if key:sub(1, 1) == 'k' then
        report(tonumber(bag:sub(8)), value)
    end
end)
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("burst".to_owned());
    let state = StartupState::new(&config);
    let mut sync = OneSync::for_test_with_state(2, false, state.clone());
    let world = sync.create_script_world();
    let (incoming, mut events) = mpsc::channel(crate::server::INCOMING_EVENT_CAPACITY);
    let (send, outgoing) = mpsc::channel(16);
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
    let transport = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(sync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: state.clone(),
            }))
            .run(socket, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let resume = tokio::sync::Notify::new();
    let exercise = async {
        let (mut client, peer) = connect_client(address, &first, 42).await;
        next_kind(&mut client, HANDSHAKE).await;
        let (mut observer, other) = connect_client(address, &second, 43).await;
        next_kind(&mut observer, HANDSHAKE).await;
        if matches!(input, Input::Bulk) {
            {
                let mut settings = StartupState::write(&state);
                settings.set_convar(b"rateLimiter_netEvent_rate", b"0");
                settings.set_convar(b"rateLimiter_netEventFlood_rate", b"0");
            }
            for _ in 0..540 {
                client
                    .peer_mut(peer)
                    .send(GAME_CHANNEL, &input.packet(1, 0))?;
            }
            client.flush();
            tokio::time::timeout(Duration::from_secs(3), async {
                while sessions.connected_count() == 2 {
                    client.service().unwrap();
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await?;
            resume.notify_one();
            let (name, data) = next_probe_event(&mut observer).await;
            assert_eq!(name, b"probe:total");
            let (count, reason): (u32, String) = rmp_serde::from_slice(&data)?;
            assert_eq!(reason, "Reliable network event overflow.");
            assert_eq!(count, 200);
            assert!(sessions.has_player(2));
            return Ok(());
        }
        {
            let mut settings = StartupState::write(&state);
            for (name, burst) in [
                ("netEvent", "2"),
                ("netEventFlood", "2"),
                ("stateBag", "2"),
                ("stateBagFlood", "4"),
            ] {
                settings.set_convar(format!("rateLimiter_{name}_rate").as_bytes(), b"0");
                settings.set_convar(
                    format!("rateLimiter_{name}_burst").as_bytes(),
                    burst.as_bytes(),
                );
            }
        }
        for value in 1..=4 {
            client
                .peer_mut(peer)
                .send(GAME_CHANNEL, &input.packet(1, value))?;
        }
        client.flush();
        expect_report(&mut observer, 1, 1, 1).await?;
        expect_report(&mut observer, 1, 2, 2).await?;
        if matches!(input, Input::Resource | Input::StateBag) {
            let mut settings = StartupState::write(&state);
            settings.set_convar(b"rateLimiter_netEvent_burst", b"1");
            settings.set_convar(b"rateLimiter_stateBag_burst", b"1");
        }
        observer
            .peer_mut(other)
            .send(GAME_CHANNEL, &input.packet(2, 6))?;
        observer.flush();
        expect_report(&mut observer, 2, 6, 3).await?;
        assert_eq!(sessions.connected_count(), 2);
        client
            .peer_mut(peer)
            .send(GAME_CHANNEL, &input.packet(1, 5))?;
        client.flush();
        tokio::time::timeout(Duration::from_secs(3), async {
            while sessions.has_player(1) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        assert!(sessions.has_player(2));
        observer
            .peer_mut(other)
            .send(GAME_CHANNEL, &input.packet(2, 7))?;
        observer.flush();
        expect_report(&mut observer, 2, 7, 4).await
    };
    let result = tokio::select! {
        result = exercise => result,
        _ = async {
            if matches!(input, Input::Bulk) {
                resume.notified().await;
            }
            runtime.run(&config, commands, output, &mut events, mpsc::channel(1).1, |_| {}).await
        } => unreachable!(),
    };
    transport.abort();
    result
}

#[tokio::test]
async fn resource_burst_isolated_at_lua_callback() -> Result<()> {
    check_burst(Input::Resource).await
}

#[tokio::test]
async fn latent_burst_isolated_at_lua_callback() -> Result<()> {
    check_burst(Input::Latent).await
}

#[tokio::test]
async fn state_bag_burst_isolated_at_lua_callback() -> Result<()> {
    check_burst(Input::StateBag).await
}

#[tokio::test]
async fn delivers_accepted_callbacks_after_lua_resumes_before_player_dropped() -> Result<()> {
    check_burst(Input::Bulk).await
}
