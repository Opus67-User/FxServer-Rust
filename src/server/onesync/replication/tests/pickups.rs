use super::*;

#[test]
fn client_pickup_enters_the_object_pool_and_is_removed_by_script_deletion() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);

    let mut pickup = BitOutput::default();
    pickup.write(13, 32);
    pickup.write(32, 0x8f707c18);
    pickup.write(1, 0);
    pickup.write(1, 1);
    pickup.write(1, 1);
    pickup.write(13, 26);
    pickup.write(10, 513);
    pickup.write(10, 511);
    pickup.write(6, 25);
    pickup.write(1, 1);
    pickup.write(13, 36);
    pickup.write(18, 123);
    pickup.write(18, 456);
    pickup.write(3, 0);

    assert!(world.entity_pool(3).is_empty());
    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Create {
            object_id: 3,
            uniqifier: 4,
            entity_type: 7,
            creation_token: 1,
            payload: pickup.bytes,
        }]),
        |_| true,
    )
    .unwrap();

    let handle = world.entity_for_object(3).unwrap().handle;
    assert!(world.resolve_creation(handle, true));
    assert_eq!(world.entity_pool(3), [handle]);
    assert_eq!(world.entity_coordinates(handle), Some([54.0, -54.0, 25.0]));
    sync.frame(20, 100).unwrap();
    assert!(sync.players[&20].visible.contains_key(&3));

    world.request_entity_deletion(handle);
    sync.process_world(101);
    assert!(world.entity_pool(3).is_empty());
    assert!(world.entity_for_handle(handle).is_none());
    assert!(sync.players[&20].pending_removals.contains_key(&(3, 4)));
}

#[test]
fn client_pickup_placement_can_be_deleted_without_entering_the_pools() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
    };
    use std::fs;

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);

    let object = world
        .spawn(
            0xb7d06f24,
            SpawnKind::Object { dynamic: true },
            [0.0, 0.0, 25.0, 0.0],
            1,
        )
        .unwrap();
    sync.process_world(100);

    let mut placement = BitOutput::default();
    placement.write(13, 58);
    placement.write(1, 0);
    placement.write(1, 0);
    placement.write(18, 200);
    placement.write(1, 1);
    placement.write(18, 100);
    placement.write(19, 262144);
    placement.write(1, 1);
    placement.write(13, 2);
    placement.write(2, 2);
    placement.write(1, 1);
    placement.write(13, 3);
    placement.write(3, 5);

    sync.handle(
        10,
        ClientPacket::Clones(vec![ClientClone::Create {
            object_id: 3,
            uniqifier: 4,
            entity_type: 8,
            creation_token: 1,
            payload: placement.bytes,
        }]),
        |_| true,
    )
    .unwrap();

    let entity = world.entity_for_object(3).unwrap();
    assert!(world.resolve_creation(entity.handle, true));
    assert_eq!(
        (entity.net_type, entity.kind, entity.first_owner),
        (8, 0, Some(10))
    );
    assert_eq!(
        world
            .entity_coordinates(entity.handle)
            .map(|pos| pos.map(f32::round)),
        Some([21.0, -11.0, 508.0])
    );
    assert_eq!(world.entity_pool(3), [object]);
    assert!(world.entity_pool(2).is_empty());
    sync.frame(20, 101).unwrap();
    assert!(sync.players[&20].visible.contains_key(&3));

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    let probe = root.join("placement_probe");
    fs::create_dir_all(&probe)?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        probe.join("probe.lua"),
        r#"
local placement = NetworkGetEntityFromNetworkId(3)
assert(GetNetTypeFromEntity(placement) == 8)
local function check(handle, expected)
    local result = table.pack(DoesEntityExist(handle))
    assert(result.n == 1 and result[1] == expected)
    assert(math.type(result[1]) == math.type(expected))
    assert(Citizen.InvokeNative(0x3ac90869, handle) == expected)
    assert(Citizen.InvokeNative(0x3ac90869, handle, Citizen.ResultAsInteger()) == (expected or 0))
end
check(0, false)
check(placement, 1)
DeleteEntity(placement)
check(placement, 1)
SetConvar('placement_checked', 'yes')
"#,
    )?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_owned();
    config.start_resources.push("placement_probe".to_owned());
    let state = StartupState::new(&config);
    let _scripts = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        state.clone(),
        None,
        None,
        Some(world.clone()),
    )?;
    assert_eq!(
        StartupState::read(&state).text_convar("placement_checked"),
        "yes"
    );
    sync.process_world(102);
    assert!(world.entity_for_handle(entity.handle).is_none());
    assert_eq!(world.entity_pool(3), [object]);
    assert!(sync.players[&10].pending_removals.contains_key(&(3, 4)));
    assert!(sync.players[&20].pending_removals.contains_key(&(3, 4)));
    Ok(())
}
