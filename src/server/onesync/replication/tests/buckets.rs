use super::*;

#[test]
fn lua_bucket_lockdown_validates_clone_admission_and_preserves_reservations() -> anyhow::Result<()>
{
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let directory = tempfile::tempdir()?;
    let resources = directory.path().join("resources");
    let resource = resources.join("bucket_lockdown");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        include_str!("../../../../../tests/fixtures/onesync-bucket-lockdown/config.lua"),
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_owned();
    config.start_resources.push("bucket_lockdown".to_owned());
    let world = ScriptWorld::default();
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&resources)?,
        &config,
        StartupState::new(&config),
        None,
        None,
        Some(world.clone()),
    )?;
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    sync.add_peer(30);
    assert_eq!(world.set_player_bucket(10, 5), Some(0));
    assert_eq!(world.set_player_bucket(20, 6), Some(0));
    assert_eq!(world.set_player_bucket(30, 8), Some(0));
    let (token, handle, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
    assert_eq!(owner, 10);
    for (peer, clones) in [
        (
            20,
            vec![
                create(20),
                automobile(21, 100, 7, 0),
                automobile(22, 100, 5, 0),
                automobile(23, 100, 7, token),
            ],
        ),
        (
            10,
            vec![
                create(10),
                automobile(11, 100, 5, 0),
                automobile(12, 100, 7, token),
            ],
        ),
        (30, vec![create(30), automobile(31, 100, 7, 0)]),
    ] {
        sync.handle(peer, ClientPacket::Clones(clones), |_| true)
            .unwrap();
    }
    assert_eq!(
        sync.entities.keys().copied().collect::<Vec<_>>(),
        [10, 12, 20, 22, 30, 31]
    );
    assert_eq!(world.entity_for_object(12).unwrap().handle, handle);
    assert!(sync.players[&10].pending_removals.contains_key(&(11, 14)));
    assert!(sync.players[&20].pending_removals.contains_key(&(21, 14)));

    world.set_lockdown(5, b"inactive");
    sync.handle(
        10,
        ClientPacket::Clones(vec![automobile(11, 100, 7, 0)]),
        |_| true,
    )
    .unwrap();
    assert!(world.entity_for_object(11).is_none());
    assert!(sync.frame(10, 1).is_some());
    sync.handle(
        10,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: 11,
            uniqifier: 14,
        }]),
        |_| true,
    );
    assert!(!sync.players[&10].pending_removals.contains_key(&(11, 14)));
    sync.handle(
        10,
        ClientPacket::Clones(vec![automobile(11, 100, 7, 0)]),
        |_| true,
    )
    .unwrap();
    assert!(world.entity_for_object(11).is_some());
    Ok(())
}

#[test]
fn global_lockdown_applies_only_without_an_explicit_bucket_mode() {
    use crate::config::StartupState;

    let mut onesync = OneSync::for_test(4);
    let world = onesync.create_script_world();
    let convar = b"sv_entityLockdown";
    {
        let mut state = StartupState::write(&onesync.state);
        assert_eq!(state.convar(convar), Some(b"inactive".as_slice()));
        assert!(state.set_convar(convar, b"StRiCt").is_some());
        assert!(state.set_convar(convar, b"invalid").is_none());
        assert_eq!(state.convar(convar), Some(b"strict".as_slice()));
    }
    let sync = &mut onesync.replication;
    world.set_lockdown(2, b"inactive");
    world.set_lockdown(3, b"strict");

    for (peer, object, bucket, admitted) in
        [(10, 11, 1, false), (20, 21, 2, true), (30, 31, 3, false)]
    {
        sync.add_peer(peer);
        assert_eq!(world.set_player_bucket(peer, bucket), Some(0));
        sync.handle(
            peer,
            ClientPacket::Clones(vec![create(peer), automobile(object, 100, 7, 0)]),
            |_| true,
        )
        .unwrap();
        assert!(world.entity_for_object(peer).is_some());
        assert_eq!(world.entity_for_object(object).is_some(), admitted);
    }

    assert!(
        StartupState::write(&onesync.state)
            .set_convar(convar, b"OFF")
            .is_some()
    );
    assert_eq!(
        StartupState::read(&onesync.state).convar(convar),
        Some(b"inactive".as_slice())
    );
    for (peer, object, admitted) in [(10, 12, true), (20, 22, true), (30, 32, false)] {
        sync.handle(
            peer,
            ClientPacket::Clones(vec![automobile(object, 100, 7, 0)]),
            |_| true,
        )
        .unwrap();
        assert_eq!(world.entity_for_object(object).is_some(), admitted);
    }
}

#[test]
fn population_toggles_preserve_grid_assignments() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    let mut population = Population::default();

    for (player, object, bucket) in [(10, 1, 0), (20, 2, 7)] {
        sync.add_peer(player);
        world.set_player_bucket(player, bucket);
        sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
            .unwrap();
        let events = world.events();
        let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
            panic!("missing player creation");
        };
        assert!(world.resolve_creation(*handle, true));
        set_position(
            &mut sync.entities.get_mut(&object).unwrap().tree,
            28,
            29,
            512,
            true,
        );
    }

    assert_eq!(population.update(0, sync.population_positions()).len(), 2);
    assert_eq!(
        population.update(100, sync.population_positions()).len(),
        50
    );
    world.set_population(7, false);
    assert!(
        population
            .update(101, sync.population_positions())
            .is_empty()
    );
    world.set_population(7, true);
    assert!(
        population
            .update(102, sync.population_positions())
            .is_empty()
    );
}

#[test]
fn script_world_filters_clone_scope_and_replays_bag_state_on_bucket_entry() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    for (player, object) in [(10, 1), (20, 2)] {
        sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
            .unwrap();
        let events = world.events();
        let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
            panic!("missing player creation")
        };
        assert!(world.resolve_creation(*handle, true));
    }

    assert_eq!(world.set_player_bucket(20, 7), Some(0));
    let (token, handle, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
    assert_eq!(owner, 10);
    assert!(
        world
            .add_entity(
                3,
                20,
                0,
                token,
                EntityData {
                    coordinates: Coordinates {
                        has_position: false,
                        position: [0.0; 3],
                        seat: None,
                    },
                    exiting_vehicle: None,
                    mount: None,
                    model: 0,
                    population: 0,
                    velocity: [0.0; 3],
                    angular_velocity: [0.0; 3],
                    rotation: [0.0; 3],
                    desired_heading: 0.0,
                    health: Health::default(),
                    flags: EntityFlags::default(),
                    appearance: VehicleAppearance::default(),
                    player_sync: PlayerSync::default(),
                    train: None,
                    origin: EntityOrigin::default(),
                }
            )
            .is_err()
    );
    let mut clone = land_entity(3, 0, 2);
    let ClientClone::Create { creation_token, .. } = &mut clone else {
        unreachable!()
    };
    *creation_token = token;
    sync.handle(10, ClientPacket::Clones(vec![clone]), |_| true)
        .unwrap();
    assert_eq!(world.entity_for_object(3).unwrap().handle, handle);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 10);
    assert!(world.resolve_creation(handle, true));
    assert!(world.set_state_bag(b"entity:3", b"key", b"\xa5value", true));
    assert_eq!(
        world
            .entity_from_state_bag_name(b"entity:3")
            .map(|entity| entity.handle),
        Some(handle)
    );

    let mut sent = SentBags::default();
    sync.frame(20, 20).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&3));
    assert!(sync.state_bag_updates(20, &mut sent).is_empty());

    assert_eq!(world.set_player_bucket(20, 0), Some(7));
    sync.frame(20, 25).unwrap();
    assert!(sync.players[&20].visible.contains_key(&3));
    let mut updates = sync.state_bag_updates(20, &mut sent);
    let update = updates.pop().unwrap();
    assert_eq!(update.payload, b"\0\x09entity:3\0\0\x04key\0\xa5value");
    update.mark_sent(&mut sent);
    assert!(sync.state_bag_updates(20, &mut sent).is_empty());

    assert_eq!(world.set_player_bucket(20, 7), Some(0));
    sync.frame(20, 50).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&3));
    assert!(sync.state_bag_updates(20, &mut sent).is_empty());

    assert_eq!(world.set_player_bucket(20, 0), Some(7));
    for frame in 51..=75 {
        sync.frame(20, frame).unwrap();
    }
    assert!(sync.players[&20].visible.contains_key(&3));
    assert_eq!(sync.state_bag_updates(20, &mut sent).len(), 1);

    let (token, rejected, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
    let mut clone = land_entity(4, 0, 2);
    if let ClientClone::Create { creation_token, .. } = &mut clone {
        *creation_token = token;
    }
    sync.handle(owner, ClientPacket::Clones(vec![clone]), |_| true)
        .unwrap();
    assert!(!world.resolve_creation(rejected, false));
    sync.process_world(0);
    sync.frame(owner, 75).unwrap();
    assert!(!sync.entities.contains_key(&4));
    assert!(world.entity_for_handle(rejected).is_none());

    sync.remove_peer(10);
    assert_eq!(world.entity_for_handle(handle).unwrap().owner, 20);
    assert!(world.state_bag_value(b"entity:3", b"key").is_some());
    world.request_entity_deletion(handle);
    sync.process_world(80);
    assert!(world.entity_for_handle(handle).is_none());
    assert!(world.state_bag_value(b"entity:3", b"key").is_none());
    assert!(world.entity_from_state_bag_name(b"entity:3").is_none());
}

#[test]
fn lua_culling_overrides_change_one_sync_clone_scope() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
        server::WorldEvent,
    };
    use std::fs;

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.add_peer(20);
    sync.handle(
        10,
        ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
        |_| true,
    );
    sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
    for event in world.events() {
        if let WorldEvent::Creating(handle) = event {
            assert!(world.resolve_creation(handle, true));
        }
    }
    let vehicle = world.entity_for_object(25).unwrap().handle;
    set_position(
        &mut sync.entities.get_mut(&27).unwrap().tree,
        28,
        29,
        512,
        true,
    );
    set_position(
        &mut sync.entities.get_mut(&25).unwrap().tree,
        16,
        17,
        514,
        false,
    );

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("culling_probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
local entity = NetworkGetEntityFromNetworkId(25)
assert(entity ~= 0)
assert(SetPlayerCullingRadius('20', 42.0) == 0x7fedcafe)
assert(SetEntityDistanceCullingRadius(entity, 96.0) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x8a2fbad4, '20', 108.0) == 0x7fedcafe)
assert(SetPlayerCullingRadius('20', -1.0) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x8a2fbad4, '20', -1.0, Citizen.ResultAsInteger()) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x8a2fbad4, '9999', 90.0) == false)
assert(Citizen.InvokeNative(0xd3a183a3, entity, -120.0) == 0x7fedcafe)
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("culling_probe".into());
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        StartupState::new(&config),
        None,
        None,
        Some(world.clone()),
    )?;

    sync.frame(20, 1).unwrap();
    assert!(sync.players[&20].visible.contains_key(&25));
    assert_eq!(
        world.read().culling_radius_squared(20, 25),
        Some(120.0 * 120.0)
    );
    world.set_entity_culling_radius(vehicle, 0.0);
    assert_eq!(
        world.read().culling_radius_squared(20, 25),
        Some(108.0 * 108.0)
    );
    let mut population = Population::default();
    population.update(0, [(20, 0, [0.0; 2])].into_iter());
    population.update(100, [(20, 0, [0.0; 2])].into_iter());
    sync.frame_with_population(20, 2, Some(&population))
        .unwrap();
    assert!(sync.players[&20].visible.contains_key(&25));
    sync.frame(20, 3).unwrap();
    assert!(!sync.players[&20].visible.contains_key(&25));
    assert!(
        sync.players[&20].pending_removals[&(25, 14)]
            .culled_type
            .is_some()
    );
    assert!(sync.players[&20].visible.contains_key(&24));

    world.set_player_culling_radius(20, 0.0);
    assert_eq!(world.read().culling_radius_squared(20, 25), None);
    sync.handle(
        20,
        ClientPacket::Acks(vec![Ack::Remove {
            object_id: 25,
            uniqifier: 14,
        }]),
        |_| false,
    );
    assert_eq!(world.set_player_bucket(20, 7), Some(0));
    sync.frame_with_population(20, 4, Some(&population))
        .unwrap();
    assert!(!sync.players[&20].visible.contains_key(&25));
    assert_eq!(world.set_player_bucket(20, 0), Some(7));
    sync.frame(20, 5).unwrap();
    assert!(sync.players[&20].visible.contains_key(&25));
    Ok(())
}

#[test]
fn clients_cannot_create_blocked_models_but_server_scripts_can() {
    use crate::config::StartupState;

    let mut onesync = OneSync::for_test(4);
    let world = onesync.create_script_world();
    let model = |name: &str| crate::hash::rage_hash(name.bytes()) as usize;
    StartupState::write(&onesync.state)
        .set_convar(b"sv_blockedModels", b"rhino, Hydra;-2096818938 0x64");
    let sync = &mut onesync.replication;
    sync.add_peer(10);
    sync.handle(10, ClientPacket::Clones(vec![create(10)]), |_| true)
        .unwrap();
    let (token, _, _) = world.reserve_vehicle([0.0; 3]).unwrap();
    for (object, model, token, admitted) in [
        (11, model("rhino"), 0, false),
        (12, model("hydra"), 0, false),
        (13, model("technical"), 0, false),
        (14, 100, 0, false),
        (15, model("blista"), 0, true),
        (16, model("rhino"), token, true),
    ] {
        sync.handle(
            10,
            ClientPacket::Clones(vec![automobile(object, model, 7, token)]),
            |_| true,
        )
        .unwrap();
        assert_eq!(world.entity_for_object(object).is_some(), admitted);
        let refused = sync.players[&10]
            .pending_removals
            .contains_key(&(object, 14));
        assert_eq!(refused, !admitted, "{object}");
    }
    let blista = world.entity_for_object(15).unwrap();
    let changed = crate::server::onesync::world::EntityData {
        model: model("rhino") as u32,
        ..Default::default()
    };
    world.update_entity(15, changed);
    assert!(
        world
            .entity_for_object(15)
            .is_none_or(|entity| entity.handle == blista.handle)
    );
    assert!(world.take_script_removals().contains(&15));
}

#[test]
fn a_player_who_holds_a_blocked_weapon_cannot_send_explosions() {
    use crate::config::StartupState;
    use crate::server::onesync::{GameEvent, world::EntityData};

    let mut onesync = OneSync::for_test(4);
    let world = onesync.create_script_world();
    world.test_player(1, [0.; 3]);
    let hash = |name: &str| crate::hash::rage_hash(name.bytes());
    let mut wire = vec![0];
    wire.extend(hash("EXPLOSION_EVENT").to_le_bytes());
    wire.extend([0; 3]);
    let event = GameEvent::read(&wire, 13, 3889).unwrap();
    let state = onesync.state.clone();
    for (list, weapon, blocked) in [
        ("weapon_rpg", "weapon_rpg", true),
        ("weapon_rpg", "weapon_grenade", false),
        ("", "weapon_rpg", false),
    ] {
        let mut data = EntityData::default();
        data.flags.current_weapon = hash(weapon);
        world.update_entity(101, data);
        StartupState::write(&state).set_convar(b"sv_blockedWeapons", list.as_bytes());
        let config = StartupState::read(&state);
        assert_eq!(onesync.blocks_weapon(1, &event, Some(&config)), blocked);
        assert!(!onesync.blocks_weapon(2, &event, Some(&config)));
    }
}
