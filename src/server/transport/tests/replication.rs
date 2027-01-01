use super::*;
use tokio::sync::watch;

pub(super) fn send(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    name: &[u8],
    args: &[u8],
) -> Result<()> {
    let packet = message(
        SERVER_EVENT,
        &[&(name.len() as u16).to_le_bytes(), name, args],
    );
    client.peer_mut(peer).send(GAME_CHANNEL, &packet)?;
    client.flush();
    Ok(())
}

async fn status(client: &mut Host<StdUdpSocket>, enabled: bool) {
    loop {
        let (_, event) = next_kind(client, packet_type("msgNetEvent")).await;
        let (name, args) = split_client_event(&event.data()[6..]).unwrap();
        if name == b"rust_client:fog" {
            assert_eq!(rmp_serde::from_slice::<[bool; 1]>(args).unwrap(), [enabled]);
            return;
        }
    }
}

async fn create(client: &mut Host<StdUdpSocket>) -> u64 {
    loop {
        let (_, frame) = next_kind(client, packet_type("msgPackedClones")).await;
        let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384).unwrap();
        if read_bits(&bits, 67, 3) == 1 {
            return read_bits(&bits, 70, 13);
        }
    }
}

async fn culled(client: &mut Host<StdUdpSocket>, object: u64) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (_, frame) = next_kind(client, packet_type("msgPackedClones")).await;
            let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384).unwrap();
            if read_bits(&bits, 67, 3) == 3 {
                assert_eq!(read_bits(&bits, 70, 1), 1);
                assert_eq!(read_bits(&bits, 71, 13), object);
                return;
            }
        }
    })
    .await?;
    Ok(())
}

pub(super) fn walled_map() -> Result<tempfile::TempDir> {
    walls_at(&[27.], -43.)
}

fn walls_at(places: &[f32], top: f32) -> Result<tempfile::TempDir> {
    let root = tempfile::tempdir()?;
    let mut file = b"FXLOS001".to_vec();
    file.extend((places.len() as u32).to_le_bytes());
    for &x in places {
        file.extend([1, 0, 0, 0]);
        for value in [x, -10., top, x, 10., top, x, 0., -60.] {
            file.extend(value.to_le_bytes());
        }
    }
    std::fs::write(root.path().join("fog-of-war.bin"), file)?;
    Ok(root)
}

#[test]
fn the_ground_is_the_highest_surface_below_the_point() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = b"FXLOS001".to_vec();
    let floors = [-20., 10., 10.0005, 40.];
    file.extend((floors.len() as u32 + 1).to_le_bytes());
    let slope = [0., 0., 100., 10., 0., 110., 0., 10., 100.];
    let flat = floors.map(|z| [-50., -50., z, 50., -50., z, 0., 50., z]);
    for triangle in flat.iter().chain([&slope]) {
        file.extend([1, 0, 0, 0]);
        for value in triangle {
            file.extend(f32::to_le_bytes(*value));
        }
    }
    std::fs::write(root.path().join("fog-of-war.bin"), file)?;
    let mut sync = OneSync::for_test(2);
    sync.enable_fog_for_test(root.path())?;
    let world = sync.create_script_world();
    let ground = |x: f32, y: f32, z: f32| world.ground([x, y, z]).unwrap();
    let near = |found: Option<f32>, z: f32| found.is_some_and(|found| (found - z).abs() < 0.01);
    assert!(near(ground(-5., -5., 1000.), 40.));
    assert!(near(ground(-5., -5., 40.), 40.));
    assert!(near(ground(-5., -5., 39.), 10.));
    assert!(near(ground(-5., -5., 9.), -20.));
    assert!(near(ground(4., 2., 200.), 104.));
    assert_eq!(ground(-5., -5., -21.), None);
    assert_eq!(ground(400., 0., 1000.), None);
    assert_eq!(ground(0., 0., f32::NAN), None);
    assert_eq!(ground(0., 0., -5000.), None);
    Ok(())
}

#[test]
fn scripts_see_walls_with_the_setting_alone_while_the_map_changes() -> Result<()> {
    let root = walled_map()?;
    let mut sync = OneSync::for_test(2);
    let without_map = sync.create_script_world();
    assert_eq!(without_map.line_of_sight([0.; 3], [1.; 3]), None);
    {
        let state = sync.test_state();
        let mut state = crate::config::StartupState::write(&state);
        state.server_root = root.path().to_owned();
        state.set_convar(b"sv_mapNatives", b"true");
    }
    sync.load_map_for_test()?;
    assert!(!sync.fog_enabled());
    let world = sync.create_script_world();
    let (near, far) = ([20., 0., -50.], [34., 0., -50.]);
    let asking = world.clone();
    let asked = std::thread::spawn(move || {
        (0..2_000).all(|_| asking.line_of_sight(near, far) == Some(false))
    });
    for now in 0..2_000 {
        sync.process_world(now);
    }
    assert!(asked.join().unwrap());
    assert_eq!(world.line_of_sight(far, near), Some(false));
    assert_eq!(world.line_of_sight(near, [26., 5., -50.]), Some(true));
    assert_eq!(
        world.line_of_sight([20., 0., -40.], [34., 0., -40.]),
        Some(true)
    );
    assert_eq!(world.line_of_sight([f32::NAN; 3], far), Some(false));
    Ok(())
}

pub(super) fn spawn_behind_wall(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object: u64,
    x: u64,
) {
    send_transform_test_clones(
        client,
        peer,
        &[
            (3, 1),
            (16, 14),
            (13, object),
            (32, 7),
            (4, 11),
            (12, 15),
            (13, 5),
            (5, 25),
            (7, 0),
            (1, 1),
            (13, 26),
            (10, x),
            (10, 512),
            (6, 24),
            (1, 1),
            (13, 37),
            (37, 0),
            (4, 0),
        ],
    );
}

#[tokio::test]
async fn routes_onesync_arrays_to_late_peers_in_their_bucket() {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await.unwrap();
    let server_address = server.local_addr().unwrap();
    let sessions = Sessions::new(3);
    let tokens: Vec<_> = (1..=3)
        .map(|guid| {
            sessions
                .admit(local.into(), guid, format!("Peer {guid}"))
                .unwrap()
        })
        .collect();
    let world = crate::server::onesync::ScriptWorld::default();
    let mut onesync = OneSync::for_test(3);
    onesync.set_script_world(world.clone());
    let task = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .run(server, Discovery::new("OneSync", "", "", "3".into(), 0)),
    );

    let (mut owner, owner_peer) = connect_client(server_address, &tokens[0], 1).await;
    next_kind(&mut owner, HANDSHAKE).await;
    let (mut other, other_peer) = connect_client(server_address, &tokens[1], 2).await;
    next_kind(&mut other, HANDSHAKE).await;
    assert_eq!(world.set_player_bucket(2, 7), Some(0));

    let kind = packet_type(ARRAY_UPDATE_MESSAGE);
    owner
        .peer_mut(owner_peer)
        .send(
            GAME_CHANNEL,
            &message(ARRAY_UPDATE_MESSAGE, &[&[4, 49, 0, 3, 0], b"a\0b"]),
        )
        .unwrap();
    owner.flush();
    assert!(
        tokio::time::timeout(Duration::from_millis(150), next_kind(&mut other, kind))
            .await
            .is_err()
    );
    let (mut late, late_peer) = connect_client(server_address, &tokens[2], 3).await;
    next_kind(&mut late, HANDSHAKE).await;
    let (channel, update) = next_kind(&mut late, kind).await;
    assert_eq!(channel, GAME_CHANNEL);
    assert_eq!(
        read_message(update.data()).unwrap().1,
        [4, 1, 0, 49, 0, 0, 0, 3, 0, 0, 0, b'a', 0, b'b']
    );

    other
        .peer_mut(other_peer)
        .send(
            GAME_CHANNEL,
            &message(ARRAY_UPDATE_MESSAGE, &[&[4, 49, 0, 1, 0, b'B']]),
        )
        .unwrap();
    other.flush();
    for (from, to, owner_id, expected) in [(0, 7, 2, &b"B"[..]), (7, 0, 1, &b"a\0b"[..])] {
        assert_eq!(world.set_player_bucket(3, to), Some(from));
        let (_, update) = next_kind(&mut late, kind).await;
        let body = read_message(update.data()).unwrap().1;
        assert_eq!(body[..7], [4, owner_id, 0, 49, 0, 0, 0]);
        assert_eq!(&body[11..], expected);
    }

    assert_eq!(world.set_player_bucket(2, 0), Some(7));
    let (_, update) = next_kind(&mut other, kind).await;
    assert_eq!(read_message(update.data()).unwrap().1[11..], *b"a\0b");
    owner
        .peer_mut(owner_peer)
        .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))
        .unwrap();
    owner.flush();
    tokio::time::timeout(Duration::from_secs(3), async {
        while world.player_bucket(1).is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    late.peer_mut(late_peer)
        .send(
            GAME_CHANNEL,
            &message(ARRAY_UPDATE_MESSAGE, &[&[4, 49, 0, 1, 0, 42]]),
        )
        .unwrap();
    late.flush();
    let (_, replacement) = next_kind(&mut other, kind).await;
    assert_eq!(
        read_message(replacement.data()).unwrap().1,
        [4, 3, 0, 49, 0, 0, 0, 1, 0, 0, 0, 42]
    );
    task.abort();
}

#[tokio::test]
async fn fog_camera_events_change_only_the_senders_view_over_enet() -> Result<()> {
    let root = walled_map()?;
    let mut sync = OneSync::for_test(2);
    sync.enable_fog_for_test(root.path())?;
    let state = sync.test_state();
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let task = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(sync))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let (mut a, pa) = connect_client(address, &first, 42).await;
    next_kind(&mut a, HANDSHAKE).await;
    let (mut b, pb) = connect_client(address, &second, 43).await;
    next_kind(&mut b, HANDSHAKE).await;
    for (client, peer, object, x) in [(&mut a, pa, 1, 512), (&mut b, pb, 65, 513)] {
        next_kind(client, packet_type("msgObjectIds")).await;
        spawn_behind_wall(client, peer, object, x);
        next_kind(client, packet_type("msgPackedAcks")).await;
        send(client, peer, b"rust_client:ready\0", &[0x90])?;
        status(client, true).await;
    }
    let short = Duration::from_millis(120);
    assert!(tokio::time::timeout(short, create(&mut a)).await.is_err());
    send(
        &mut a,
        pa,
        b"rust_client:camera\0",
        &rmp_serde::to_vec(&(-1, 0., 0., 3.))?,
    )?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), create(&mut a)).await?,
        65
    );
    assert!(tokio::time::timeout(short, create(&mut b)).await.is_err());
    culled(&mut a, 65).await?;
    StartupState::write(&state).set_convar(b"sv_enableFogOfWar", b"false");
    status(&mut a, false).await;
    status(&mut b, false).await;
    StartupState::write(&state).set_convar(b"sv_enableFogOfWar", b"true");
    status(&mut a, true).await;
    task.abort();
    Ok(())
}

#[tokio::test]
async fn a_hit_from_a_hidden_player_reaches_the_victim_as_script_damage() -> Result<()> {
    let world = crate::server::ScriptWorld::default();
    let mut sync = OneSync::for_test(2);
    sync.set_script_world(world.clone());
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let task = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(sync))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let (mut attacker, attacker_peer) = connect_client(address, &first, 42).await;
    next_kind(&mut attacker, HANDSHAKE).await;
    let (mut victim, victim_peer) = connect_client(address, &second, 43).await;
    next_kind(&mut victim, HANDSHAKE).await;
    for (client, peer, object, x) in [
        (&mut attacker, attacker_peer, 1, 512),
        (&mut victim, victim_peer, 65, 513),
    ] {
        next_kind(client, packet_type("msgObjectIds")).await;
        spawn_behind_wall(client, peer, object, x);
        next_kind(client, packet_type("msgPackedAcks")).await;
        let ped = world.entity_for_object(object as u16).unwrap();
        world.resolve_creation(ped.handle, true);
    }
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), create(&mut victim)).await?,
        1
    );
    let packet = game_datagram(
        &[1, 2, 0],
        "WEAPON_DAMAGE_EVENT",
        1,
        false,
        &crate::server::onesync::HEADSHOT,
    );
    attacker
        .peer_mut(attacker_peer)
        .send(DATA_CHANNEL, &packet)?;
    attacker.flush();
    let game_event = next_kind(&mut victim, packet_type(GAME_EVENT_MESSAGE));
    tokio::time::timeout(Duration::from_secs(2), game_event).await?;

    world.set_player_visibility(1, false, false);
    culled(&mut victim, 1).await?;
    attacker
        .peer_mut(attacker_peer)
        .send(DATA_CHANNEL, &packet)?;
    attacker.flush();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let (_, event) = next_kind(&mut victim, packet_type("msgNetEvent")).await;
            let (name, args) = split_client_event(&event.data()[6..]).unwrap();
            if name == b"rust_client:damage" {
                assert_eq!(
                    rmp_serde::from_slice::<(u32, bool, Option<u16>)>(args).unwrap(),
                    (457, true, None)
                );
                return;
            }
        }
    })
    .await?;
    let game_event = next_kind(&mut victim, packet_type(GAME_EVENT_MESSAGE));
    assert!(
        tokio::time::timeout(Duration::from_millis(150), game_event)
            .await
            .is_err()
    );
    task.abort();
    Ok(())
}

#[tokio::test]
async fn scripts_learn_about_a_shot_through_a_wall_before_its_damage_event() -> Result<()> {
    use crate::{
        config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime,
        server::script_events::GameEvents,
    };

    let root = walls_at(&[26., 28.], -30.)?;
    let probe = root.path().join("shots");
    std::fs::create_dir(&probe)?;
    std::fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        probe.join("server.lua"),
        r#"
local seen = ''
RegisterNetEvent('playerShotThroughWall', function(shooter, victim, hit)
    seen = seen .. ('%s %q %q %s %s %s|'):format(source, shooter, victim, hit.weapon, hit.distance, hit.count)
end)
AddEventHandler('weaponDamageEvent', function()
    SetConvar('seen', seen .. 'damage')
end)
"#,
    )?;
    let mut sync = OneSync::for_test(2);
    let world = sync.create_script_world();
    let state = sync.test_state();
    {
        let mut state = StartupState::write(&state);
        state.server_root = root.path().to_owned();
        state.set_convar(b"sv_shotCheck", b"true");
    }
    sync.load_map_for_test()?;
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 43, "Second".into()).unwrap();
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (_console, commands) = mpsc::channel(1);
    let (output, _outputs) = mpsc::channel(1);
    let mut config = ServerConfig::default();
    config.server_root = root.path().to_path_buf();
    config.start_resources.push("shots".into());
    let mut scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(root.path())?,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        Some(world),
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(sync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: state.clone(),
            }))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );
    let exercise = async {
        let (mut attacker, attacker_peer) = connect_client(address, &first, 42).await;
        next_kind(&mut attacker, HANDSHAKE).await;
        let (mut victim, victim_peer) = connect_client(address, &second, 43).await;
        next_kind(&mut victim, HANDSHAKE).await;
        for (client, peer, object, x) in [
            (&mut attacker, attacker_peer, 1, 512),
            (&mut victim, victim_peer, 65, 513),
        ] {
            next_kind(client, packet_type("msgObjectIds")).await;
            spawn_behind_wall(client, peer, object, x);
            next_kind(client, packet_type("msgPackedAcks")).await;
        }
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), create(&mut victim)).await?,
            1
        );
        let forged = rmp_serde::to_vec(&("9", "8", [0]))?;
        send(
            &mut attacker,
            attacker_peer,
            b"playerShotThroughWall\0",
            &forged,
        )?;
        for _ in 0..12 {
            send(&mut victim, victim_peer, b"alive\0", &[0x90])?;
            for client in [&mut attacker, &mut victim] {
                let quiet = next_kind(client, 0);
                let _ = tokio::time::timeout(Duration::from_millis(50), quiet).await;
            }
        }
        let shot = game_datagram(
            &[1, 2, 0],
            "WEAPON_DAMAGE_EVENT",
            1,
            false,
            &crate::server::onesync::HEADSHOT,
        );
        attacker.peer_mut(attacker_peer).send(DATA_CHANNEL, &shot)?;
        attacker.flush();
        let game_event = next_kind(&mut victim, packet_type(GAME_EVENT_MESSAGE));
        tokio::time::timeout(Duration::from_secs(2), game_event).await?;
        assert_eq!(
            StartupState::read(&state).text_convar("seen"),
            r#" "1" "2" 3219281620 54.0 1|damage"#
        );
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(20), exercise) => result??,
        _ = scripts.run(commands, output, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}

#[tokio::test]
async fn bypass_ace_and_can_see_native_control_visibility_over_enet() -> Result<()> {
    tokio::try_join!(reveal_through_wall(false), reveal_through_wall(true))?;
    Ok(())
}

async fn reveal_through_wall(big: bool) -> Result<()> {
    use crate::{
        config::{ConsoleInput, ServerConfig, StartupCommand},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
        server::sessions::PlayerIdentity,
    };

    let root = walled_map()?;
    let probe = root.path().join("reveal");
    std::fs::create_dir(&probe)?;
    std::fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        probe.join("server.lua"),
        r#"
RegisterCommand('see', function(_, args)
    SetCanSeePlayer(args[1], args[2] == 'true', args[3] == 'true')
end, true)
SetCanSeePlayer(9999, false)
assert(not pcall(SetCanSeePlayer, nil, true))
"#,
    )?;
    let mut sync = OneSync::for_test(2);
    sync.enable_fog_for_test(root.path())?;
    if big {
        sync.enable_big_for_test();
    }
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
    let admin_token = admit(42, "aa")?;
    let target_token = admit(43, "bb")?;
    let (incoming, mut client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(16);
    let (console, commands) = mpsc::channel(4);
    let (output, _outputs) = mpsc::channel(1);
    let mut config = ServerConfig::default();
    config.server_root = root.path().to_path_buf();
    config.start_resources.push("reveal".into());
    config.startup_commands = ConsoleInput::line(
        "add_ace group.admin bypassFOW allow; add_principal identifier.license:aa group.admin",
    )
    .map(StartupCommand::Console)
    .collect();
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
    let target_ped = if big { 5 } else { 65 };
    let exercise = async {
        let (mut admin, admin_peer) = connect_client(address, &admin_token, 42).await;
        next_kind(&mut admin, HANDSHAKE).await;
        let (mut target, target_peer) = connect_client(address, &target_token, 43).await;
        next_kind(&mut target, HANDSHAKE).await;
        for (client, peer, object, x) in [
            (&mut admin, admin_peer, 1, 512),
            (&mut target, target_peer, target_ped, 513),
        ] {
            next_kind(client, packet_type("msgObjectIds")).await;
            spawn_behind_wall(client, peer, object, x);
            next_kind(client, packet_type("msgPackedAcks")).await;
        }
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), create(&mut admin)).await?,
            target_ped
        );
        let short = Duration::from_millis(150);
        assert!(
            tokio::time::timeout(short, create(&mut target))
                .await
                .is_err()
        );
        console
            .send(CommandRequest::Terminal(
                "remove_ace group.admin bypassFOW allow".into(),
            ))
            .await?;
        culled(&mut admin, target_ped).await?;
        console
            .send(CommandRequest::Terminal("see 2 true true".into()))
            .await?;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), create(&mut target)).await?,
            1
        );
        assert!(
            tokio::time::timeout(short, create(&mut admin))
                .await
                .is_err()
        );
        console
            .send(CommandRequest::Terminal("see 1 false".into()))
            .await?;
        culled(&mut target, 1).await?;
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(8), exercise) => result??,
        _ = scripts.run(commands, output, &mut client_events, mpsc::channel(1).1, |_| {}) => unreachable!(),
    }
    transport.abort();
    Ok(())
}

#[tokio::test]
async fn arq_style_changes_reach_an_admitted_peer() -> Result<()> {
    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(1);
    let token = sessions.admit(local.into(), 42, "First".into()).unwrap();
    let sync = OneSync::for_test(1);
    let state = sync.test_state();
    let task = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(sync))
            .run(server, Discovery::new("OneSync", "", "", "1".into(), 0)),
    );
    let (mut client, _) = connect_client(address, &token, 42).await;
    for style in [0, 1, 0] {
        let (channel, frame) = next_kind(&mut client, packet_type("msgFrame")).await;
        assert_eq!(channel, GAME_CHANNEL);
        assert_eq!(
            read_message(frame.data()).unwrap().1,
            [0, 0, 0, 0, 0, style]
        );
        StartupState::write(&state).set_convar(
            b"onesync_automaticResend",
            if style == 0 { b"true" } else { b"false" },
        );
    }
    task.abort();
    Ok(())
}

#[tokio::test]
async fn sends_population_grid_deltas_and_keeps_a_disabled_bucket_on_the_wire() -> Result<()> {
    const PLAYER_AT_ORIGIN: &[u8] = b"\x20\x01\xc0\x01\x00\x00\x00\x07\xb0\x0d\x00\x2e\x40\x40\x29\x00\x40\x10\x0c\x80\x00\x00\x00\xe0";

    let local = Ipv4Addr::LOCALHOST;
    let socket = UdpSocket::bind((local, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(1);
    let token = sessions
        .admit(local.into(), 42, "First".into())
        .map_err(anyhow::Error::msg)?;
    let world = crate::server::ScriptWorld::default();
    let mut onesync = OneSync::for_test(1);
    onesync.set_script_world(world.clone());
    onesync.enable_population_for_test();
    let task = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .run(socket, Discovery::new("OneSync", "", "", "1".to_owned(), 0)),
    );
    let (mut client, peer) = connect_client(address, &token, 42).await;
    next_kind(&mut client, HANDSHAKE).await;
    next_kind(&mut client, packet_type("msgObjectIds")).await;

    let bytes = lz4_flex::block::compress(PLAYER_AT_ORIGIN);
    let route = message(
        "msgRoute",
        &[
            &u16::MAX.to_le_bytes(),
            &((bytes.len() + 4) as u16).to_le_bytes(),
            &packet_type("netclones").to_le_bytes(),
            &bytes,
        ],
    );
    client.peer_mut(peer).send(DATA_CHANNEL, &route)?;
    client.flush();
    let (channel, snapshot) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
    assert_eq!(channel, DATA_CHANNEL);
    let (_, initial) = read_message(snapshot.data()).unwrap();
    assert_eq!(&initial[..8], &[0, 0, 0, 0, 128, 0, 0, 0]);
    assert_eq!(initial[8..], [0, 0, 255, 255].repeat(32));

    for index in 0..25_u8 {
        let (channel, update) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
        assert_eq!(channel, DATA_CHANNEL);
        assert_eq!(
            read_message(update.data()).unwrap().1,
            &[
                index * 4,
                0,
                0,
                0,
                4,
                0,
                0,
                0,
                52 + index / 5,
                52 + index % 5,
                1,
                0
            ],
        );
    }
    world.set_population(0, false);
    assert!(
        tokio::time::timeout(
            Duration::from_millis(150),
            next_kind(&mut client, packet_type("msgWorldGrid3")),
        )
        .await
        .is_err()
    );
    world.set_player_bucket(1, 7);
    let (channel, cleared) = next_kind(&mut client, packet_type("msgWorldGrid3")).await;
    assert_eq!(channel, DATA_CHANNEL);
    assert_eq!(cleared.data(), snapshot.data());
    task.abort();
    Ok(())
}

#[tokio::test]
async fn uses_the_advertised_clone_width_in_admitted_onesync_sessions() -> Result<()> {
    use crate::config::OneSyncSettings;
    use std::{
        io::{Read, Write},
        net::TcpStream,
    };
    use tokio::net::TcpListener;

    fn fields(iter: impl IntoIterator<Item = (usize, u64)>) -> Vec<u8> {
        let mut bits = Vec::new();
        let mut offset = 0_usize;
        for (width, field) in iter {
            for shift in (0..width).rev() {
                if offset.is_multiple_of(8) {
                    bits.push(0);
                }
                bits[offset / 8] |= (((field >> shift) & 1) as u8) << (7 - offset % 8);
                offset += 1;
            }
        }
        bits
    }

    async fn admit(address: SocketAddr, guid: u64) -> Result<serde_json::Value> {
        tokio::task::spawn_blocking(move || {
                let mut stream = TcpStream::connect(address)?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let body = format!("method=initConnect&name=Probe{guid}&guid={guid}&protocol=12&gameName=gta5");
                write!(stream, "POST /client HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len())?;
                let mut response = String::new();
                stream.read_to_string(&mut response)?;
                let (_, body) = response.split_once("\r\n\r\n").context("missing HTTP response body")?;
                Ok(serde_json::from_str(body)?)
            }).await?
    }

    fn send_player(
        client: &mut Host<StdUdpSocket>,
        peer: PeerID,
        object: u16,
        width: usize,
    ) -> Result<()> {
        let tree = fields([
            (width, 5),
            (5, 25),
            (7, 0),
            (1, 1),
            (width, 26),
            (10, 512),
            (10, 512),
            (6, 24),
            (1, 1),
            (width, 37),
            (37, 0),
        ]);
        let packed = fields(
            [
                (3, 1),
                (16, 14),
                (width, u64::from(object)),
                (32, 7),
                (4, 11),
                (12, tree.len() as u64),
            ]
            .into_iter()
            .chain(tree.into_iter().map(|byte| (8, u64::from(byte))))
            .chain([(3, 7)]),
        );
        let compressed = lz4_flex::block::compress(&packed);
        let route = message(
            "msgRoute",
            &[
                &u16::MAX.to_le_bytes(),
                &((compressed.len() + 4) as u16).to_le_bytes(),
                &packet_type("netclones").to_le_bytes(),
                &compressed,
            ],
        );
        client.peer_mut(peer).send(DATA_CHANNEL, &route)?;
        client.flush();
        Ok(())
    }

    for (extended, big) in [(false, false), (true, false), (false, true), (true, true)] {
        let local = Ipv4Addr::LOCALHOST;
        let socket = UdpSocket::bind((local, 0)).await?;
        let game_address = socket.local_addr()?;
        let listener = TcpListener::bind((local, 0)).await?;
        let http_address = listener.local_addr()?;
        let sessions = Sessions::new(2);
        let mut onesync = OneSync::for_test_with_id_width(2, extended);
        if big {
            onesync.enable_big_for_test();
        }
        let world = onesync.create_script_world();
        if extended {
            for _ in 0..128 {
                onesync.grant(99, 64);
            }
        }
        let mut config = crate::config::ServerConfig::default();
        config.local_game = true;
        let app = crate::server::client::router(
            Some(sessions.clone()),
            http_address,
            Some(OneSyncSettings {
                big,
                extended_ids: extended,
                population: false,
            }),
            watch::channel(Default::default()).1,
            StartupState::new(&config),
            None,
        );
        let http = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
        });
        let game = tokio::spawn(
            Transport::new(sessions)
                .with_onesync(Some(onesync))
                .run(socket, Discovery::new("OneSync", "", "", "2".to_owned(), 0)),
        );
        let first_init = admit(http_address, 42).await?;
        let second_init = admit(http_address, 43).await?;
        for init in [&first_init, &second_init] {
            assert_eq!(init["onesync"], true);
            assert_eq!(init["onesync_big"], big);
            assert_eq!(init["onesync_lh"], extended);
            assert_eq!(init["maxClients"], 2);
        }
        let (mut first, first_peer) =
            connect_client(game_address, first_init["token"].as_str().unwrap(), 42).await;
        let (_, response) = next_kind(&mut first, HANDSHAKE).await;
        assert!(
            read_message(response.data())
                .unwrap()
                .1
                .starts_with(b" 1 -1 -1 128 ")
        );
        let (mut second, second_peer) =
            connect_client(game_address, second_init["token"].as_str().unwrap(), 43).await;
        let (_, response) = next_kind(&mut second, HANDSHAKE).await;
        assert!(
            read_message(response.data())
                .unwrap()
                .1
                .starts_with(if big {
                    b" 2 -1 -1 128 "
                } else {
                    b" 2 -1 -1 127 "
                })
        );

        let first_object = if extended { 8193_u16 } else { 1 };
        let grant_size = if big { 4 } else { 64 };
        let second_object = first_object + grant_size;
        if big {
            for (client, id, name) in [(&mut first, 1, "Probe42"), (&mut second, 2, "Probe43")] {
                let (_, event) = next_kind(client, packet_type("msgNetEvent")).await;
                assert_slot_event(&event, b"onPlayerJoining\0", id, name, 128);
            }
        }
        let width = if extended { 16 } else { 13 };
        for (client, peer, object) in [
            (&mut first, first_peer, first_object),
            (&mut second, second_peer, second_object),
        ] {
            let (_, grant) = next_kind(client, packet_type("msgObjectIds")).await;
            let [low, high] = (object - 1).to_le_bytes();
            assert_eq!(
                read_message(grant.data()).unwrap().1,
                [1, 0, low, high, (grant_size - 1) as u8, 0]
            );
            send_player(client, peer, object, width)?;
            let (channel, ack) = next_kind(client, packet_type("msgPackedAcks")).await;
            assert_eq!(channel, DATA_CHANNEL);
            let bits = lz4_flex::block::decompress(&ack.data()[12..], 64)?;
            assert_eq!(
                bits,
                fields([(3, 1), (width, u64::from(object)), (16, 14), (3, 7)])
            );
            let events = world.events();
            let handle = events
                .iter()
                .find_map(|event| match event {
                    crate::server::WorldEvent::Creating(handle) => Some(*handle),
                    _ => None,
                })
                .context("missing player creation")?;
            assert_eq!(world.entity_for_handle(handle).unwrap().object_id, object);
            assert!(world.resolve_creation(handle, true));
        }

        if big {
            let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
            assert_slot_event(&event, b"onPlayerJoining\0", 2, "Probe43", 127);
        }

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (_, frame) = next_kind(&mut second, packet_type("msgPackedClones")).await;
                let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384)?;
                if read_bits(&bits, 67, 3) == 1 {
                    assert_eq!(read_bits(&bits, 70, width), u64::from(first_object));
                    assert_eq!(read_bits(&bits, 70 + width, 16), 1);
                    return Ok::<(), anyhow::Error>(());
                }
            }
        })
        .await??;

        let model = 0xeb70_965f;
        let handle = world
            .spawn(model, crate::server::SpawnKind::Automobile, [0.0; 4], 0)
            .context("missing server spawn handle")?;
        let server_object = world.entity_for_handle(handle).unwrap().object_id;
        assert_eq!(server_object, if extended { 65_534 } else { 8191 });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (_, frame) = next_kind(&mut first, packet_type("msgPackedClones")).await;
                let bits = lz4_flex::block::decompress(&frame.data()[12..], 16_384)?;
                if read_bits(&bits, 67, 3) == 1
                    && read_bits(&bits, 70, width) == u64::from(server_object)
                {
                    let entity_type = 70 + width + 16;
                    assert_eq!(read_bits(&bits, entity_type, 4), 0);
                    let payload = entity_type + 4 + 32 + 16 + 64 + 32 + 12;
                    assert_eq!(read_bits(&bits, payload, 32), u64::from(model));
                    return Ok::<(), anyhow::Error>(());
                }
            }
        })
        .await??;
        if big {
            world.set_player_bucket(2, 9);
            let (_, event) = next_kind(&mut first, packet_type("msgNetEvent")).await;
            assert_slot_event(&event, b"onPlayerDropped\0", 2, "Probe43", 127);
        }
        first
            .peer_mut(first_peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        first.flush();
        let (_, grant) = next_kind(&mut first, packet_type("msgObjectIds")).await;
        let ranges = read_message(grant.data()).unwrap().1;
        assert_eq!(ranges.len(), 6);
        assert_eq!(&ranges[4..], &[if big { 5 } else { 31 }, 0]);
        game.abort();
        http.abort();
    }
    Ok(())
}

async fn pending_peer(server_address: SocketAddr, token: &str) -> (Host<StdUdpSocket>, PeerID) {
    let socket = StdUdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = Host::new(
        socket,
        HostSettings {
            channel_limit: 2,
            peer_limit: 1,
            ..HostSettings::default()
        },
    )
    .unwrap();
    let peer = client
        .connect(server_address, 2, token_hash(token))
        .unwrap()
        .id();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if matches!(
                client.service().unwrap().map(rusty_enet::Event::no_ref),
                Some(EventNoRef::Connect { .. })
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    (client, peer)
}

#[tokio::test]
async fn udp_endpoints_share_player_slots_across_reconnects() {
    let local = Ipv4Addr::LOCALHOST;
    let a = UdpSocket::bind((local, 0)).await.unwrap();
    let b = UdpSocket::bind((local, 0)).await.unwrap();
    let left = a.local_addr().unwrap();
    let right = b.local_addr().unwrap();
    let sessions = Sessions::new(2);
    let reserve = |guid| sessions.admit(local.into(), guid, format!("P{guid}"));
    let first = reserve(1).unwrap();
    let second = reserve(2).unwrap();
    let full = || assert_eq!(reserve(3).unwrap_err(), "The local game server is full.");
    full();
    let (_tx, rx) = watch::channel(None);
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .run_many(
                vec![a, b],
                Discovery::new("OneSync", "", "", "2".into(), 0),
                rx,
                || {},
            ),
    );
    let (mut original, id) = connect_client(left, &first, 1).await;
    next_kind(&mut original, HANDSHAKE).await;
    assert_eq!(sessions.connected_count(), 1);
    full();
    let (mut other, _) = connect_client(right, &second, 2).await;
    next_kind(&mut other, HANDSHAKE).await;
    assert_eq!(sessions.connected_count(), 2);
    full();
    original.peer_mut(id).disconnect_now(0);
    tokio::time::timeout(Duration::from_secs(3), async {
        while sessions.connected_count() != 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let (mut reconnected, _) = connect_client(right, &reserve(1).unwrap(), 1).await;
    next_kind(&mut reconnected, HANDSHAKE).await;
    assert_eq!(sessions.connected_count(), 2);
    full();
    task.abort();
}

#[tokio::test]
async fn udp_endpoints_allow_admission_after_64_pending_peers_on_one_port() {
    let local = Ipv4Addr::LOCALHOST;
    let a = UdpSocket::bind((local, 0)).await.unwrap();
    let b = UdpSocket::bind((local, 0)).await.unwrap();
    let left = a.local_addr().unwrap();
    let right = b.local_addr().unwrap();
    let sessions = Sessions::new(2);
    let first = sessions.admit(local.into(), 1, "First".into()).unwrap();
    let second = sessions.admit(local.into(), 2, "Second".into()).unwrap();
    let (_tx, rx) = watch::channel(None);
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(OneSync::for_test(2)))
            .run_many(
                vec![a, b],
                Discovery::new("OneSync", "", "", "2".into(), 0),
                rx,
                || {},
            ),
    );
    let mut pending = Vec::new();
    for _ in 0..64 {
        pending.push(pending_peer(left, &first).await);
    }
    assert_eq!(sessions.connected_count(), 0);
    let (mut other, _) = connect_client(right, &second, 2).await;
    next_kind(&mut other, HANDSHAKE).await;
    assert_eq!(sessions.connected_count(), 1);
    task.abort();
}
