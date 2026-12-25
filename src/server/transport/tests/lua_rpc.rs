use super::rpc_comparison::{
    expect_ped_inventory, expect_ped_protection, expect_ped_setters, expect_ped_task_resets,
    expect_vehicle_setters,
};
use super::*;

#[tokio::test]
async fn routes_lua_transform_alias_and_vehicle_rpcs_over_enet() -> Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
        server::ScriptWorld,
    };
    use std::fs;

    let local = Ipv4Addr::LOCALHOST;
    let server = UdpSocket::bind((local, 0)).await?;
    let address = server.local_addr()?;
    let sessions = Sessions::new(3);
    let token_one = sessions
        .admit(local.into(), 42, "First".into())
        .map_err(anyhow::Error::msg)?;
    let token_two = sessions
        .admit(local.into(), 43, "Second".into())
        .map_err(anyhow::Error::msg)?;
    let (incoming, _client_events) = mpsc::channel(16);
    let (server_events, outgoing) = mpsc::channel(128);
    let world = ScriptWorld::default();
    let mut onesync = OneSync::for_test(3);
    onesync.set_script_world(world.clone());
    let task = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: StartupState::new(&ServerConfig::default()),
            }))
            .run(server, Discovery::new("OneSync", "", "", "2".into(), 0)),
    );

    let (mut owner, owner_peer) = connect_client(address, &token_one, 42).await;
    let (mut observer, observer_peer) = connect_client(address, &token_two, 43).await;
    for peer in [&mut owner, &mut observer] {
        next_kind(peer, HANDSHAKE).await;
        next_kind(peer, packet_type("msgObjectIds")).await;
    }

    for (client, peer, object) in [
        (&mut owner, owner_peer, 1),
        (&mut observer, observer_peer, 65),
    ] {
        send_transform_test_clones(
            client,
            peer,
            &[
                (3, 1),
                (16, 14),
                (13, object),
                (32, 0),
                (4, 11),
                (12, 4),
                (13, 5),
                (5, 0b11001),
                (14, 0),
            ],
        );
        next_kind(client, packet_type("msgPackedAcks")).await;
        let entity = world.entity_for_object(object as u16).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
    }
    send_transform_test_clones(
        &mut owner,
        owner_peer,
        &[
            (3, 1),
            (16, 14),
            (13, 2),
            (32, 0),
            (4, 0),
            (12, 8),
            (13, 5),
            (5, 0b11001),
            (13, 5),
            (5, 0b11001),
            (28, 0),
        ],
    );
    next_kind(&mut owner, packet_type("msgPackedAcks")).await;
    let vehicle = world.entity_for_object(2).unwrap();
    assert!(world.resolve_creation(vehicle.handle, true));

    let directory = tempfile::tempdir()?;
    let probe = directory.path().join("transform_rpc");
    fs::create_dir(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    let script = probe.join("probe.lua");
    fs::write(
            &script,
            [
                include_str!("../../../../tests/fixtures/onesync-vehicle-rpc/native_vehicle_rpc/server.lua"),
                include_str!("../../../../tests/fixtures/onesync-ped-appearance/native_ped_appearance/server.lua"),
                include_str!("../../../../tests/fixtures/onesync-ped-weapon/native_ped_weapon/server.lua"),
                include_str!("../../../../tests/fixtures/onesync-ped-task-reset/native_ped_task_reset/server.lua"),
                include_str!("../../../../tests/fixtures/onesync-ped-protection/native_ped_protection/server.lua"),
                r#"
local player = 1
local vehicle = NetworkGetEntityFromNetworkId(2)
assert(vehicle ~= 0)
assert(Citizen.InvokeNative(0xdf70b41b, player, vector3(100.25, -5.5, 2.75), true, false, 1, nil) == false)
assert(SetEntityRotation(vehicle, 1.0, -2.0, 3.0, 2, true) == false)
assert(Citizen.InvokeNative(0xff5a1988, vehicle, 4.0, -5.5, 6.25) == false)
assert(FreezeEntityPosition(vehicle, true) == false)
assert(SetEntityHeading(vehicle, 32) == false)
assert(SetEntityHeading(-1, 180.0) == false)
assert(SetEntityHeading(0x2ffff, 180.0) == false)
run_cases("live", vehicle)
run_ped_cases("live", NetworkGetEntityFromNetworkId(1))
run_ped_inventory("live", NetworkGetEntityFromNetworkId(1))
run_ped_task_resets("live", NetworkGetEntityFromNetworkId(1))
run_ped_protection("live", NetworkGetEntityFromNetworkId(1))
local pending = CreateVehicle('blista', vector3(1.25, -2.5, 3.75), 45.0, true, false)
assert(pending ~= 0)
assert(SetEntityHeading(pending, 125.5) == false)
"#,
            ]
            .concat(),
        )?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("transform_rpc".to_owned());
    let start = || {
        ScriptRuntime::start_with_state(
            &catalog,
            &config,
            StartupState::new(&config),
            Some(sessions.clone()),
            Some(server_events.clone()),
            Some(world.clone()),
        )
    };
    let _scripts = start()?;

    let resource = rage_hash(b"transform_rpc".iter().copied());
    expect_rpc(
        &mut owner,
        0x0684_3da7_060a_026b,
        resource,
        1,
        &[
            &100.25_f32.to_le_bytes(),
            &(-5.5_f32).to_le_bytes(),
            &2.75_f32.to_le_bytes(),
            &[1, 0, 1, 0],
        ],
    )
    .await;
    expect_rpc(
        &mut owner,
        0x8524_a8b0_171d_5e07,
        resource,
        2,
        &[
            &1.0_f32.to_le_bytes(),
            &(-2.0_f32).to_le_bytes(),
            &3.0_f32.to_le_bytes(),
            &2_i32.to_le_bytes(),
            &[1],
        ],
    )
    .await;
    expect_rpc(
        &mut owner,
        0x1c99_bb7b_6e96_d16f,
        resource,
        2,
        &[
            &4.0_f32.to_le_bytes(),
            &(-5.5_f32).to_le_bytes(),
            &6.25_f32.to_le_bytes(),
        ],
    )
    .await;
    expect_rpc(&mut owner, 0x428c_a6db_d109_4446, resource, 2, &[&[1]]).await;
    expect_rpc(
        &mut owner,
        0x8e25_30aa_8ada_980e,
        resource,
        2,
        &[&32_u32.to_le_bytes()],
    )
    .await;
    expect_vehicle_setters(&mut owner, resource, 2).await;
    expect_ped_setters(&mut owner, resource, 1).await;
    expect_ped_inventory(&mut owner, resource, 1).await;
    expect_ped_task_resets(&mut owner, resource, 1).await;
    expect_ped_protection(&mut owner, resource, 1).await;
    let (channel, create) = next_kind(&mut owner, packet_type("msgRpcNative")).await;
    assert_eq!(channel, GAME_CHANNEL);
    let (_, body) = read_message(create.data()).unwrap();
    assert_eq!(&body[..8], &0xaf35_d0d2_5830_51b0_u64.to_le_bytes());
    let token = u32::from_le_bytes(body[12..16].try_into().unwrap());
    assert_eq!(
        &body[16..20],
        &rage_hash(b"blista".iter().copied()).to_le_bytes()
    );
    let transform = [1.25_f32, -2.5, 3.75, 45.0].map(f32::to_le_bytes);
    assert_eq!(&body[20..36], transform.as_flattened());
    assert_eq!(&body[36..], &[1, 0]);
    expect_rpc(
        &mut owner,
        0x8e25_30aa_8ada_980e,
        resource,
        token | 0x8000_0000,
        &[&125.5_f32.to_le_bytes()],
    )
    .await;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(&mut observer, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );

    tokio::time::timeout(Duration::from_secs(3), async {
        while world.entity_for_object(2).unwrap().owner != 2 {
            send_transform_test_clones(&mut owner, owner_peer, &[(3, 4), (16, 2), (13, 2)]);
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await?;
    fs::write(
        &script,
        r#"
local vehicle = NetworkGetEntityFromNetworkId(2)
local wrapper = setmetatable({}, {__data = function() return vehicle end})
assert(SetEntityHeading(wrapper, {__data = 135.5}) == false)
assert(SetVehicleAlarm(wrapper, {__data = true}) == false)
"#,
    )?;
    let _scripts = start()?;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(&mut observer, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    send_transform_test_clones(
        &mut observer,
        observer_peer,
        &[(3, 2), (16, 14), (13, 2), (12, 0)],
    );
    expect_rpc(
        &mut observer,
        0x8e25_30aa_8ada_980e,
        resource,
        2,
        &[&135.5_f32.to_le_bytes()],
    )
    .await;
    expect_rpc(&mut observer, 0xcde5_e70c_1ddb_954c, resource, 2, &[&[1]]).await;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(&mut owner, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    fs::write(
        &script,
        r#"
assert(rawequal(ApplyPedOverlay, AddPedDecorationFromHashes))
assert(rawequal(SetPedDecoration, AddPedDecorationFromHashes))
assert(rawequal(SetPedHairColor, SetPedHairTint))
assert(rawequal(N_0xce5d0e5e315db238, AddBlipForArea))
assert(select('#', ApplyPedOverlay(1, 'collection', 55)) == 1)
assert(SetPedDecoration(1, 0x87654321, -1) == false)
assert(SetPedHairColor(1, 5, 6) == false)
local area = AddBlipForArea(10.0, -20.0, 30.0, 40.0, 50.0)
local alias = N_0xce5d0e5e315db238(vector3(11.0, -21.0, 31.0), 41.0, 51.0)
assert(math.type(area) == 'integer' and math.type(alias) == 'integer')
assert(area == 0x1000001 and alias == 0x1000002)
assert(SetPedHairColor(1, 7, 8) == false)
"#,
    )?;
    let _scripts = start()?;
    expect_rpc(
        &mut owner,
        0x5f5d_1665_e352_a839,
        resource,
        1,
        &[
            &rage_hash(b"collection".iter().copied()).to_le_bytes(),
            &55_i32.to_le_bytes(),
        ],
    )
    .await;
    expect_rpc(
        &mut owner,
        0x5f5d_1665_e352_a839,
        resource,
        1,
        &[&0x8765_4321_u32.to_le_bytes(), &(-1_i32).to_le_bytes()],
    )
    .await;
    expect_rpc(
        &mut owner,
        0x4cff_c654_54c9_3a49,
        resource,
        1,
        &[&5_i32.to_le_bytes(), &6_i32.to_le_bytes()],
    )
    .await;

    async fn expect_blips(client: &mut Host<StdUdpSocket>, resource: u32) {
        for (token, dimensions) in [
            (1, [10.0_f32, -20.0, 30.0, 40.0, 50.0]),
            (2, [11.0, -21.0, 31.0, 41.0, 51.0]),
        ] {
            let wire = dimensions.map(f32::to_le_bytes);
            let fields = wire.each_ref().map(|value| &value[..]);
            expect_rpc(client, 0xce5d_0e5e_315d_b238, resource, token, &fields).await;
        }
    }
    expect_blips(&mut owner, resource).await;
    expect_blips(&mut observer, resource).await;

    let late_token = sessions
        .admit(local.into(), 44, "Late".into())
        .map_err(anyhow::Error::msg)?;
    let (mut late, late_peer) = connect_client(address, &late_token, 44).await;
    next_kind(&mut late, HANDSHAKE).await;
    next_kind(&mut late, packet_type("msgObjectIds")).await;
    send_transform_test_clones(
        &mut late,
        late_peer,
        &[
            (3, 1),
            (16, 14),
            (13, 129),
            (32, 0),
            (4, 11),
            (12, 4),
            (13, 5),
            (5, 0b11001),
            (14, 0),
        ],
    );

    expect_blips(&mut late, resource).await;
    let ready = b"rust_client:ready\0";
    late.peer_mut(late_peer).send(
        GAME_CHANNEL,
        &message(
            SERVER_EVENT,
            &[&(ready.len() as u16).to_le_bytes(), ready, &[0x90]],
        ),
    )?;
    late.flush();
    for token in [1, 2] {
        let args = loop {
            let (channel, packet) = next_kind(&mut late, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).unwrap();
            let (name, args) = split_client_event(&body[2..]).unwrap();
            if name == b"rust_client:blip" {
                assert_eq!(channel, GAME_CHANNEL);
                break args.to_vec();
            }
        };
        let (id, kind, values): (u32, String, Vec<f32>) = rmp_serde::from_slice(&args)?;
        assert_eq!(id, token);
        assert_eq!(kind, "area");
        assert_eq!(values.len(), 5);
        assert_eq!(values[0], 9.0 + token as f32);
    }
    let (_, packet) = next_kind(&mut late, packet_type("msgNetEvent")).await;
    let (name, args) = split_client_event(&packet.data()[6..]).unwrap();
    assert_eq!(name, b"rust_client:fog");
    assert_eq!(rmp_serde::from_slice::<[bool; 1]>(args)?, [false]);
    expect_rpc(
        &mut owner,
        0x4cff_c654_54c9_3a49,
        resource,
        1,
        &[&7_i32.to_le_bytes(), &8_i32.to_le_bytes()],
    )
    .await;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            next_kind(&mut late, packet_type("msgRpcNative"))
        )
        .await
        .is_err()
    );
    task.abort();
    Ok(())
}
