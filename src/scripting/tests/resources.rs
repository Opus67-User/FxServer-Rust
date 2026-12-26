use super::*;

#[test]
fn get_all_objects_lists_live_objects_in_creation_order() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("object_pool");
    fs::create_dir(&directory)?;
    fs::write(
        directory.join("fxmanifest.lua"),
        include_str!("../../../tests/fixtures/onesync-object-pool/fxmanifest.lua"),
    )?;
    fs::write(
        directory.join("server.lua"),
        include_str!("../../../tests/fixtures/onesync-object-pool/server.lua"),
    )?;
    let catalog = ResourceCatalog::discover(root.path())?;
    let mut config = ServerConfig::default();
    config.server_root = root.path().to_owned();
    config.start_resources.push("object_pool".to_owned());
    verify_resource_assertions(&ScriptRuntime::start(&catalog, &config)?)?;

    let state = StartupState::new(&config);
    StartupState::write(&state).set_convar(b"object_pool_spawn", b"true");
    let (world, mut process_world) = crate::server::test_onesync_world();
    let runtime =
        ScriptRuntime::start_with_state(&catalog, &config, state, None, None, Some(world))?;
    let resource = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    for _ in 0..2 {
        process_world();
        scheduler::tick(
            resource.test_lua(),
            &resource.name,
            std::time::Instant::now(),
        );
    }
    verify_resource_assertions(&runtime)
}

#[test]
fn started_resources_keep_the_lua_memory_limit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("probe");
    fs::create_dir(&resource)?;
    write_manifest(
        resource.join("fxmanifest.lua"),
        "server_script 'server.lua'",
    )?;
    fs::write(resource.join("server.lua"), "")?;
    let runtime = start_scripts(&ResourceCatalog::discover(root.path())?, &["probe"])?;
    let resource = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    assert_eq!(
        resource.test_lua().set_memory_limit(MAX_LUA_MEMORY)?,
        MAX_LUA_MEMORY
    );
    Ok(())
}

#[test]
fn updates_lua_resource_state_at_the_memory_ceiling() -> Result<()> {
    let lua = new_vm()?;
    let status = ResourceStatus::new();
    status.set(ResourceState::Starting)?;
    let slot = status.bind_own_lua_slot(&lua)?;
    lua.set_memory_limit(lua.used_memory())?;

    status.set(ResourceState::Started)?;

    lua.set_memory_limit(MAX_LUA_MEMORY)?;
    assert_eq!(slot.raw_get::<String>(1)?, "started");
    assert_eq!(status.state.get().as_str(), "started");
    Ok(())
}

#[test]
fn queues_resource_ticks_and_matches_stock_null_arguments() -> Result<()> {
    let root = tempfile::tempdir()?;
    for name in ["caller", "target", "idle"] {
        let resource = root.path().join(name);
        fs::create_dir(&resource)?;
        let script = if name == "caller" {
            fs::write(resource.join("caller.lua"), "")?;
            "server_script 'caller.lua'"
        } else {
            ""
        };
        write_manifest(resource.join("fxmanifest.lua"), script)?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let mut config = ServerConfig::default();
    config.start_resources = vec!["caller".into(), "target".into()];
    let state = StartupState::new(&config);
    let runtime =
        ScriptRuntime::start_with_state(&catalog, &config, state.clone(), None, None, None)?;
    let resources = runtime.lifecycle.resources.borrow().clone();
    let caller = &resources[0];
    let target = &resources[1];
    assert!(target.lua.is_none());
    caller.test_lua().load(
            "assert(ScheduleResourceTick('missing') == false)\nassert(ScheduleResourceTick('idle') == false)"
        ).exec()?;
    assert!(!caller.status.tick_requested.get() && !target.status.tick_requested.get());
    caller
        .test_lua()
        .load(
            r#"
assert(ScheduleResourceTick('target\0ignored') == false)
assert(Citizen.InvokeNative(0xb88a73ad, 'target', Citizen.ResultAsInteger()) == 0)
"#,
        )
        .exec()?;
    assert!(target.status.tick_requested.get());
    assert!(!caller.status.tick_requested.get());
    target.status.set(ResourceState::Stopped)?;
    assert!(!target.status.tick_requested.get());
    for call in [
        "ScheduleResourceTick(nil)",
        "Citizen.InvokeNative(0xb88a73ad, nil)",
    ] {
        let error = caller
            .test_lua()
            .load(call)
            .exec()
            .expect_err("missing name");
        assert!(
            error
                .to_string()
                .contains("native 00000000b88a73ad: Argument at index 0 was null.")
        );
    }
    let _ = StartupState::write(&state).set_convar(b"monitorMode", b"1");
    caller.test_lua().load(
            "assert(ScheduleResourceTick('caller') == false)\nassert(ScheduleResourceTick(nil) == false)"
        ).exec()?;
    assert!(!caller.status.tick_requested.get());
    Ok(())
}

#[test]
fn resource_state_native_tracks_startup_and_keeps_the_final_state() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, script) in [
        (
            "first",
            r#"
assert(GetResourceState('first') == 'starting')
assert(GetResourceState('first\0ignored') == 'starting')
assert(GetResourceState(12) == 'missing')
assert(GetResourceState('second') == 'stopped')
assert(GetResourceState('idle') == 'stopped')
assert(GetResourceState('unknown') == 'missing')
assert(GetResourceState('first\0\255') == 'starting')
assert(GetResourceState('FIRST') == 'missing')
assert(GetResourceState('\255') == 'missing')
assert(GetResourceState('') == 'missing')
assert(GetResourceState(true) == 'stopped')
assert(GetResourceState(17) == 'stopped')

local calls = 0
local resource = setmetatable({}, {__tostring = function()
    calls = calls + 1
    return 'first'
end})
assert(GetResourceState(resource) == 'starting')
assert(GetResourceState(resource) == 'starting')
assert(calls == 2)

local string_meta = getmetatable('')
string_meta.__tostring = function(name)
    if name == 'first' then return 'idle' end
    return name
end
assert(GetResourceState('first') == 'stopped')
string_meta.__tostring = nil
assert(GetResourceState('first') == 'starting')
fixture_verified = true
"#,
        ),
        (
            "second",
            r#"
assert(GetResourceState('first') == 'started')
assert(GetResourceState('second') == 'starting')
assert(GetResourceState('idle') == 'stopped')
fixture_verified = true
"#,
        ),
    ] {
        let directory = root.path().join(name);
        fs::create_dir(&directory)?;
        write_manifest(
            directory.join("fxmanifest.lua"),
            "server_script 'server.lua'",
        )?;
        fs::write(directory.join("server.lua"), script)?;
    }
    for name in ["idle", "17", "true"] {
        let directory = root.path().join(name);
        fs::create_dir(&directory)?;
        write_manifest(directory.join("fxmanifest.lua"), "")?;
    }

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["first", "second"])?;
    verify_resource_assertions(&runtime)?;
    let first = runtime
        .lifecycle
        .resources
        .borrow()
        .iter()
        .find(|resource| resource.name.as_ref() == "first")
        .cloned()
        .context("first resource did not start")?;
    first
        .test_lua()
        .load(
            "assert(GetResourceState('first') == 'started')\n\
             assert(GetResourceState('second') == 'started')",
        )
        .exec()?;
    for invalid in ["", "nil", "false", "0", "-0.0"] {
        let error = first
            .test_lua()
            .load(format!("GetResourceState({invalid})"))
            .exec()
            .expect_err("null resource names must fail");
        assert!(
            error
                .to_string()
                .contains("native 000000004039b485: Argument at index 0 was null."),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn enumerates_the_same_resource_snapshot_across_script_vms() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, script) in [
        (
            "first",
            r#"
assert(GetResourceByFindIndex(0) == nil)
assert(GetResourceByFindIndex() == nil)
local count = GetNumResources()
assert(count == 3 and math.type(count) == 'integer')
fixture_verified = true
"#,
        ),
        (
            "second",
            r#"
local zero, one, two = GetResourceByFindIndex(0), GetResourceByFindIndex(1), GetResourceByFindIndex(2)
local names = {[zero] = true, [one] = true, [two] = true}
assert(names.first and names.idle and names.second)
assert(GetResourceState('idle') == 'stopped')
assert(GetResourceByFindIndex(nil) == zero)
assert(GetResourceByFindIndex(false) == zero)
assert(GetResourceByFindIndex(true) == one)
assert(GetResourceByFindIndex(0.0) == zero)
assert(GetResourceByFindIndex(-0.0) == nil)
assert(GetResourceByFindIndex(1.0) == nil)
assert(GetResourceByFindIndex('1') == nil)
assert(GetResourceByFindIndex(0x100000001) == one)
assert(GetResourceByFindIndex(-0xffffffff) == one)
assert(GetResourceByFindIndex(-2147483648) == nil)
assert(GetResourceByFindIndex(2147483647) == nil)
assert(GetResourceByFindIndex({__data = 2}) == two)
assert(GetResourceByFindIndex(setmetatable({}, {__data = function() return 1 end})) == one)
assert(GetResourceByFindIndex(-1) == nil)
assert(select('#', GetResourceByFindIndex(-1)) == 1)
assert(GetResourceByFindIndex(3) == nil)
assert(GetResourceByFindIndex(math.maxinteger) == nil)
fixture_verified = true
"#,
        ),
    ] {
        let directory = root.path().join(name);
        fs::create_dir(&directory)?;
        write_manifest(
            directory.join("fxmanifest.lua"),
            "server_script 'server.lua'",
        )?;
        fs::write(directory.join("server.lua"), script)?;
    }
    let idle = root.path().join("idle");
    fs::create_dir(&idle)?;
    write_manifest(idle.join("fxmanifest.lua"), "")?;

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["first", "second"])?;
    verify_resource_assertions(&runtime)?;
    Ok(())
}

#[test]
fn looks_up_resource_providers_and_stock_string_arguments() -> Result<()> {
    let root = tempfile::tempdir()?;
    for name in ["real", "replaced", "passive"] {
        fs::create_dir(root.path().join(name))?;
    }
    write_manifest(
        root.path().join("real/fxmanifest.lua"),
        "provide 'alias'
provide 'replaced'
server_script 'server.lua'",
    )?;
    write_manifest(root.path().join("replaced/fxmanifest.lua"), "")?;
    write_manifest(
        root.path().join("passive/fxmanifest.lua"),
        "provide 'inactive_alias'",
    )?;
    fs::write(
        root.path().join("real/server.lua"),
        r#"
assert(GetCurrentResourceName() == "real")
assert(GetResourceState("alias") == "starting")
assert(GetResourceState("replaced") == "stopped")
assert(GetResourceState("inactive_alias") == "stopped")
assert(GetResourceState(setmetatable({}, {__tostring = function() return "alias" end})) == "starting")
fixture_verified = true
"#,
    )?;

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["alias"])?;
    verify_resource_assertions(&runtime)?;
    let started = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let lua = started.test_lua();
    lua.load("assert(GetResourceState('replaced') == 'started')")
        .exec()?;
    let error = lua
        .load("return GetResourceState(false)")
        .eval::<String>()
        .expect_err("false is a null native string argument");
    assert!(
        error
            .to_string()
            .contains("native 000000004039b485: Argument at index 0 was null.")
    );
    Ok(())
}
