use super::*;

#[test]
fn runs_server_vehicle_natives_and_dispatches_creation_at_resource_startup() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("spawn_test");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        resource.join("server.lua"),
        r#"
local observed = 0

AddEventHandler('serverEntityCreated', function(entity)
    local kind = GetEntityType(entity)
    assert(kind == 2 or kind == 3)
    assert(NetworkGetEntityOwner(entity) == -1)
    assert(GetEntityOrphanMode(entity) == 2)
    observed = observed + 1
end)

AddEventHandler('entityCreating', function()
    error('a server-owned entity must bypass the creation filter')
end)

local car = CreateVehicleServerSetter('blista', 'automobile', 25.25, -50.5, 64.0, 60.0)
local bike = CreateVehicleServerSetter(0x5C23C867, 'bike', 25.25, -50.5, 64.0, 60.0)
assert(car ~= 0 and bike ~= 0 and car ~= bike)
assert(GetVehicleType(car) == 'automobile')
assert(GetVehicleType(bike) == 'bike')
local object = CreateObjectNoOffset('prop_roadcone02a', 20.25, 30.875, 15.01, false, false, true)
assert(GetEntityType(object) == 3)
local entities = {car, bike, object}
for _, kind in ipairs({'boat', 'heli', 'plane', 'submarine', 'trailer', 'train'}) do
    local handle = CreateVehicleServerSetter(1, kind, 25.25, -50.5, 64.0, 60.0)
    assert(GetEntityType(handle) == 2)
    assert(GetVehicleType(handle) == kind)
    entities[#entities + 1] = handle
end
for _, entity in ipairs(entities) do
    assert(DoesEntityExist(entity) == 1)
    local id = NetworkGetNetworkIdFromEntity(entity)
    assert(id > 0 and NetworkGetEntityFromNetworkId(id) == entity)
    assert(GetEntityOrphanMode(entity) == 0)
    SetEntityOrphanMode(entity, 2)
end
assert(SetEntityRoutingBucket(car, 9) == nil)
assert(GetEntityRoutingBucket(car) == 9)
assert(CreateVehicleServerSetter('blista', 'automobile', 1e99, 0, 0, 0) == 0)
assert(observed == 0)

local removed = 0

AddEventHandler('entityRemoved', function(handle)
    assert(handle == bike)
    local id = NetworkGetNetworkIdFromEntity(handle)
    assert(id > 0 and NetworkGetEntityFromNetworkId(id) == 0)
    assert(DoesEntityExist(handle) == false)
    assert(GetEntityType(handle) == 2 and GetEntityModel(handle) == 0x5C23C867)
    assert(NetworkGetEntityOwner(handle) == -1 and NetworkGetFirstEntityOwner(handle) == -1)
    assert(GetEntityCoords(handle).x == 25.25)
    assert(HasEntityBeenMarkedAsNoLongerNeeded(handle) == 1)
    assert(GetEntityFromStateBagName('entity:' .. id) == handle)
    assert(Entity(handle).state.last == 'seen')
    removed = removed + 1
end)

function finish_spawn_test()
    assert(observed == 9)
    local id = NetworkGetNetworkIdFromEntity(bike)
    Entity(bike).state:set('last', 'seen', true)
    assert(DeleteEntity(bike) == nil)
    assert(DoesEntityExist(bike) == 1)
    assert(HasEntityBeenMarkedAsNoLongerNeeded(bike) == false)
    local found = false
    for _, entity in ipairs(GetAllVehicles()) do
        if entity == bike then found = true end
    end
    assert(found)
    return id
end

function verify_vehicle_removed(id)
    assert(removed == 1)
    assert(not pcall(GetEntityModel, bike))
    assert(GetEntityCoords(bike).x == 0)
    assert(Citizen.InvokeNative(0x1647F1CB, bike, Citizen.ResultAsVector()).x == 0)
    assert(GetEntityFromStateBagName('entity:' .. id) == 0)
    assert(GetStateBagValue('entity:' .. id, 'last') == nil)
    assert(DoesEntityExist(bike) == false)
    assert(Citizen.InvokeNative(0x3ac90869, bike) == false)
    assert(Citizen.InvokeNative(0x3ac90869, bike, Citizen.ResultAsInteger()) == 0)
    assert(NetworkGetEntityFromNetworkId(id) == 0)
    assert(DoesEntityExist(car) == 1)
end
"#,
    )?;
    let catalog = ResourceCatalog::discover(root)?;
    let mut config = ServerConfig::default();
    config.server_root = root.to_path_buf();
    config.start_resources.push("spawn_test".to_owned());
    let (world, mut process_world) = crate::server::test_onesync_world();
    let runtime = ScriptRuntime::start_with_state(
        &catalog,
        &config,
        crate::config::StartupState::new(&config),
        None,
        None,
        Some(world),
    )?;
    runtime.dispatch_world_events();
    let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
    let invalid_type = globals
        .get::<mlua::Function>("CreateVehicleServerSetter")?
        .call::<i32>((1, "spaceship", 0, 0, 0, 0))
        .unwrap_err();
    assert!(
        invalid_type
            .to_string()
            .contains("Invalid entity type spaceship")
    );
    let valid = globals
        .get::<mlua::Function>("CreateVehicleServerSetter")?
        .call::<i32>((1, "automobile", 0, 0, 0, 0))?;
    let resource = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let lua = resource.test_lua();
    let verify_remote_scene = lua.load(
        r#"
local handle = ...
local get = GetEntityRemoteSyncedScenesAllowed
local set = SetEntityRemoteSyncedScenesAllowed
assert(get(handle) == false)
assert(set(handle, true) == 0x7fedcafe)
assert(get(handle) == 1)
assert(set(handle, 'true') == 0x7fedcafe)
assert(get(handle) == 254)
assert(Citizen.InvokeNative(0xd3fc9d88, handle, 256, Citizen.ResultAsInteger()) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x91b38fb6, handle, Citizen.ResultAsInteger()) == 0)
assert(set(handle, {__data = 2}) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x91b38fb6, handle) == 2)
assert(set(handle, 1.0) == 0x7fedcafe)
assert(get(handle) == false)
"#,
    );
    verify_remote_scene.call::<()>(valid)?;
    for call in [
        "GetEntityRemoteSyncedScenesAllowed(111)",
        "SetEntityRemoteSyncedScenesAllowed(111, true)",
        "Citizen.InvokeNative(0x91b38fb6, 111)",
        "Citizen.InvokeNative(0xd3fc9d88, 111, true)",
    ] {
        let error = lua.load(call).exec().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Tried to access invalid entity: 111")
        );
    }
    for call in [
        "SetEntityIgnoreRequestControlFilter(111, true)",
        "Citizen.InvokeNative(0x9f7f8d36, 111, true)",
    ] {
        let error = lua.load(call).exec().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("native 000000009f7f8d36: Tried to access invalid entity: 111")
        );
    }
    let invalid_mode = globals
        .get::<mlua::Function>("SetEntityOrphanMode")?
        .call::<()>((valid, 3))
        .unwrap_err();
    assert!(
        invalid_mode
            .to_string()
            .contains("to an invalid orphan mode: 3")
    );
    let id = globals
        .get::<mlua::Function>("finish_spawn_test")?
        .call::<i32>(())?;
    globals
        .get::<mlua::Function>("SetEntityOrphanMode")?
        .call::<()>((valid, 2))?;
    process_world();
    runtime.dispatch_world_events();
    globals
        .get::<mlua::Function>("verify_vehicle_removed")?
        .call::<()>(id)?;
    Ok(())
}
