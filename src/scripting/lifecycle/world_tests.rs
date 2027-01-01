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
SetEntityRoutingBucket(car, 9)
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

local received
AddEventHandler('spawn_test:proxies', function(entity, player)
    received = {entity, player}
end)

local function check_proxies(id)
    local entity, player = Entity(bike), Player('007')
    assert(type(entity) == 'table' and entity.__data == bike and entity.missing == nil)
    assert(player.__data == 7)
    assert(Entity(nil) == nil and Entity('text') == 'text')
    assert(Player(false) == false and Player(nil) == nil)
    for proxy, name in pairs({[entity] = 'Entity', [player] = 'Player'}) do
        local ok, message = pcall(function() proxy.field = 1 end)
        assert(not ok and message:find('Setting values on ' .. name .. ' is not supported at this time.', 1, true))
    end
    local decoded = msgpack.unpack(string.char(0xd4, 42, 55))
    assert(decoded.__data == 7 and getmetatable(decoded) == getmetatable(player))
    assert(msgpack.pack(player) == string.char(0xd4, 42, 55))
    assert(msgpack.unpack(msgpack.pack(entity)).__data == bike)
    TriggerEvent('spawn_test:proxies', entity, player)
    assert(received[1].__data == bike and received[2].__data == 7)
    assert(received[1].state.last == 'seen')
    GlobalState.proxy = entity
    assert(GlobalState.proxy.__data == bike)
    assert(id == NetworkGetNetworkIdFromEntity(GlobalState.proxy.__data))
end

function finish_spawn_test()
    assert(observed == 9)
    local id = NetworkGetNetworkIdFromEntity(bike)
    Entity(bike).state:set('last', 'seen', true)
    check_proxies(id)
    DeleteEntity(bike)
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

#[test]
fn ped_health_updates_reach_lua_in_reference_order() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("health_test");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        resource.join("server.lua"),
        r#"
seen = {}
for _, name in ipairs({'onPedHealthChanged', 'onPedDeath'}) do
    AddEventHandler(name, function(...)
        seen[#seen + 1] = name .. ':' .. table.concat({...}, ',')
    end)
end
"#,
    )?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("health_test".to_owned());
    let world = crate::server::ScriptWorld::default();
    let runtime = ScriptRuntime::start_with_state(
        &catalog,
        &config,
        crate::config::StartupState::new(&config),
        None,
        None,
        Some(world.clone()),
    )?;
    let [ped, attacker] = world.test_peds();
    runtime.dispatch_world_events();
    for (health, armour, source) in [
        (200, 0, 0),
        (200, 0, 0),
        (150, 0, 4),
        (150, 25, 4),
        (0, 25, 4),
        (0, 25, 4),
        (120, 0, 99),
    ] {
        world.test_health(3, health, armour, source);
    }
    runtime.dispatch_world_events();
    let seen: Vec<String> = runtime.lifecycle.resources.borrow()[0]
        .test_lua()
        .globals()
        .get("seen")?;
    assert_eq!(
        seen,
        [
            format!("onPedHealthChanged:{ped},200,150,0,0,{attacker},2725352035"),
            format!("onPedHealthChanged:{ped},150,150,0,25,{attacker},2725352035"),
            format!("onPedHealthChanged:{ped},150,0,25,25,{attacker},2725352035"),
            format!("onPedDeath:{ped},{attacker},2725352035"),
            format!("onPedHealthChanged:{ped},0,120,25,0,0,2725352035"),
        ]
    );
    Ok(())
}

fn nearby_players(manifest: &str, file: &str, source: &str) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("nearby");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        format!("fx_version 'cerulean'\ngame 'gta5'\n{manifest}\nserver_script '{file}'"),
    )?;
    std::fs::write(resource.join(file), source)?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources.push("nearby".to_owned());
    config.node_executable = std::env::var_os("NODE_EXECUTABLE").map(Into::into);
    let world = crate::server::ScriptWorld::default();
    for (id, position) in [
        (1, [0., 0., 30.]),
        (2, [40., 0., 30.]),
        (7, [0., 10., 30.]),
        (9, [0., 0., 130.]),
    ] {
        world.test_player(id, position);
    }
    let (events, mut sent) = mpsc::channel(16);
    let _runtime = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(directory.path())?,
        &config,
        crate::config::StartupState::new(&config),
        None,
        Some(events),
        Some(world),
    )?;
    let mut received = Vec::new();
    while let Ok(event) = sent.try_recv() {
        if let ServerEvent::Resource {
            target,
            name,
            payload,
        } = event
            && name.starts_with(b"near")
        {
            received.push((target, name, payload));
        }
    }
    let payload = rmp_serde::to_vec(&("hello", 5))?;
    let expected: Vec<_> = [b"near:1", b"near:2"]
        .into_iter()
        .flat_map(|name| [1, 7].map(|id| (Some(id), name.to_vec(), payload.clone())))
        .collect();
    assert_eq!(received, expected);
    Ok(())
}

#[test]
fn players_and_events_are_picked_by_distance_in_both_native_modes() -> Result<()> {
    for mode in ["", "use_experimental_fxv2_oal 'yes'"] {
        nearby_players(
            mode,
            "test.lua",
            r#"
local center = vector3(0.0, 1.0, 30.0)
local function ids(list) return table.concat(list, ',') end
assert(ids(GetPlayersInRadius(0.0, 1.0, 30.0, 20.0)) == '1,7')
assert(ids(GetPlayersInRadius(0, 1, 30, 50)) == '1,7,2')
assert(ids(GetPlayersInRadius(center, 20.0)) == '1,7')
assert(ids(GetPlayersInRadius(0.0, 9.0, 30.0, 5.0)) == '7')
assert(#GetPlayersInRadius(500.0, 0.0, 0.0, 10.0) == 0 and #GetPlayersInRadius(0.0, 0.0, 30.0, 0.0) == 0)
assert(ids(Citizen.InvokeNative(0x9AF09E1F, center, 20.0, Citizen.ResultAsObject2(msgpack.unpack))) == '1,7')
assert(TriggerClientEventInRadius('near:1', center, 20.0, 'hello', 5) == 2)
assert(TriggerClientEventInRadius('near:2', 0, 1, 30, 20, 'hello', 5) == 2)
assert(TriggerClientEventInRadius('near:3', 900.0, 0.0, 0.0, 20.0) == 0)
assert(ids(GetPlayersInBucket(0)) == '1,2,7,9' and #GetPlayersInBucket(5) == 0)
assert(GetGroundZ(center) == nil and GetGroundZ(0, 1, 30) == nil)
local blocked = HasLineOfSight(center, vector3(5.0, 1.0, 30.0))
assert(not blocked or blocked == 0)
"#,
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_players_and_events_are_picked_by_distance() -> Result<()> {
    nearby_players(
        "",
        "test.js",
        r#"
const same = (left, right) => { if (JSON.stringify(left) !== JSON.stringify(right)) throw Error(JSON.stringify(left)); };
same(GetPlayersInRadius(0, 1, 30, 20), [1, 7]);
same(GetPlayersInRadius(0.0, 1.5, 30.25, 50.5), [1, 7, 2]);
same(GetPlayersInRadius(500, 0, 0, 10), []);
same(TriggerClientEventInRadius('near:1', 0, 1, 30, 20, 'hello', 5), 2);
same(TriggerClientEventInRadius('near:2', ...[0, 1, 30], 20, 'hello', 5), 2);
same(!HasLineOfSight(0, 0, 0, 1, 1, 1), true);
same([GetPlayersInBucket(0), GetPlayersInBucket(5), GetGroundZ(0, 1, 30)], [[1, 2, 7, 9], [], null]);
"#,
    )
}
