use super::*;

#[test]
fn exposes_configured_convars_and_server_settings_across_resource_vms() -> Result<()> {
    let root = tempfile::tempdir()?;
    let config_path = root.path().join("server.toml");
    fs::write(
        &config_path,
        r#"
hostname = "Actual hostname"
gametype = "Actual type"
mapname = "Actual map"
max_clients = 64
resources_dir = "."
start_resources = ["first", "second"]
[convars]
MixedCase = "TRUE"
sv_hostname = "Ignored"
GAMETYPE = "Ignored"
mapname = "Ignored"
SV_MAXCLIENTS = "100"
"#,
    )?;
    for name in ["first", "second"] {
        let directory = root.path().join(name);
        fs::create_dir(&directory)?;
        write_manifest(
            directory.join("fxmanifest.lua"),
            "server_script 'server.lua'",
        )?;
        fs::write(
            directory.join("server.lua"),
            r#"
assert(GetConvar('sv_HOSTNAME', '') == 'Actual hostname')
assert(GetConvar('gametype', '') == 'Actual type')
assert(GetConvar('mapname', '') == 'Actual map')
assert(GetConvarInt('sv_maxclients', 0) == 64)
assert(GetConvar('mixedcase', '') == 'TRUE')
assert(GetConvarBool('MIXEDCASE', false) == 1)
assert(GetConvar('sv_registerMulticastDns', '') == 'true')
assert(GetConvarBool('SV_REGISTERMULTICASTDNS', false) == 1)
assert(GetConvar('PATH', 'unset') == 'unset')
fixture_verified = true
"#,
        )?;
    }

    let config = ServerConfig::load(&config_path)?;
    let catalog = ResourceCatalog::discover(&config.resources_dir)?;
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    assert!(runtime.names().eq(catalog.registry_names()));
    verify_resource_assertions(&runtime)?;
    Ok(())
}

#[test]
fn starts_in_configured_order_with_separate_manifest_and_resource_vms() -> Result<()> {
    let root = tempfile::tempdir()?;
    let first = root.path().join("first");
    fs::create_dir_all(first.join("scripts"))?;
    write_manifest(
        first.join("fxmanifest.lua"),
        "manifest_only = true
server_scripts {'scripts/server.lua', 'scripts/check.lua'}
shared_script 'scripts/shared.lua'",
    )?;
    fs::write(
        first.join("scripts/shared.lua"),
        "assert(manifest_only == nil)
assert(GetCurrentResourceName() == 'first')
assert(IsDuplicityVersion() == 1)
assert(GetGameName() == 'fxserver')
assert(GetHashKey('ADDER') == -1216765807)
assert(GetPlayerEP == GetPlayerEndpoint)
assert(#GetPlayers() == 0 and #GetPlayerIdentifiers('1') == 0)
assert(GetPlayers() ~= GetPlayers())
GetNumPlayerIndices = function() return 2 end
GetPlayerFromIndex = function(index) return tostring(index + 11) end
GetNumPlayerIdentifiers = function(player) assert(player == '11') return 2 end
GetPlayerIdentifier = function(player, index) return player .. ':' .. index end
local players = GetPlayers()
assert(#players == 2 and players[1] == '11' and players[2] == '12')
local ids = GetPlayerIdentifiers(players[1])
assert(#ids == 2 and ids[1] == '11:0' and ids[2] == '11:1')
sequence = 'shared'",
    )?;
    fs::write(
        first.join("scripts/server.lua"),
        "assert(sequence == 'shared')
sequence = 'server'",
    )?;
    fs::write(
        first.join("scripts/check.lua"),
        "assert(sequence == 'server')
assert(exports.second:fromEvent(21) == 42)
assert(exports.alternate:aliasOnly(21) == 22)
assert(not pcall(function() return exports.alternate:fromEvent(21) end))
assert(not pcall(function() return exports.alternate:privateMethod() end))
assert(not pcall(function() return exports.second:removed() end))
fixture_verified = true",
    )?;
    let second = root.path().join("second");
    fs::create_dir(&second)?;
    fs::write(
        second.join("__resource.lua"),
        "provide 'alternate'\nserver_script 'server.lua'",
    )?;
    fs::write(
            second.join("server.lua"),
            "assert(GetCurrentResourceName() == 'second')
assert(sequence == nil)
exports('privateMethod', function() return 'second' end)
AddEventHandler('__cfx_export_alternate_aliasOnly', function(set)
    set(function(value) return value + 1 end)
end)
AddEventHandler('__cfx_export_second_fromEvent', function(set)
    set(function(value) return value * 2 end)
end)
local removed = AddEventHandler('__cfx_export_second_removed', function(set) set(function() end) end)
RemoveEventHandler(removed)
assert(not io.open('../server.cfg') and os.execute == nil and package == nil and debug.getregistry == nil)
assert(type(load) == 'function' and dofile == nil and loadfile == nil and coroutine == nil)
fixture_verified = true",
        )?;

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["second", "first"])?;

    assert!(runtime.names().eq(catalog.registry_names()));
    verify_resource_assertions(&runtime)?;
    assert!(start_scripts(&catalog, &[])?.names().next().is_none());
    Ok(())
}

#[test]
fn loads_explicit_resource_scripts_in_the_consuming_vm() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (relative, contents) in [
        ("provider/fxmanifest.lua", "provide 'provider_alias'"),
        (
            "provider/scripts/shared.lua",
            "assert(GetCurrentResourceName() == 'consumer')
assert(GetResourceState('provider') == 'stopped')
sequence = 'shared'",
        ),
        (
            "provider/scripts/server.lua",
            "assert(GetCurrentResourceName() == 'consumer')
assert(sequence == 'shared')
sequence = 'server'",
        ),
        (
            "provider/@scripts/aliased.lua",
            "assert(sequence == 'server')
sequence = 'aliased'",
        ),
        ("provider/globbed/unexpected.lua", "unexpected = true"),
        (
            "consumer/fxmanifest.lua",
            "server_script '@provider/scripts/server.lua'
shared_script '@provider/scripts/shared.lua'
server_scripts {
    '@provider/missing.lua',
    '@unregistered/missing.lua',
    '@provider/globbed/*.lua',
    '@provider/../consumer/unexpected.lua',
    '@provider_alias/@scripts/aliased.lua',
    'verify.lua',
}",
        ),
        ("consumer/unexpected.lua", "unexpected = true"),
        (
            "consumer/verify.lua",
            "assert(sequence == 'aliased')
assert(GetResourceState('provider') == 'stopped')
assert(unexpected == nil)
fixture_verified = true",
        ),
    ] {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        if path
            .file_name()
            .is_some_and(|name| name == "fxmanifest.lua")
        {
            write_manifest(path, contents)?;
        } else {
            fs::write(path, contents)?;
        }
    }

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["consumer"])?;

    assert!(runtime.names().eq(["consumer"]));
    verify_resource_assertions(&runtime)?;
    Ok(())
}

#[test]
fn expands_manifest_globs_in_order_and_continues_after_script_errors() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("globbed");
    for path in [
        "shared/a.lua",
        "shared/b.lua",
        "shared/nested/c.lua",
        "fault/a.lua",
        "fault/b.lua",
        "server/check.lua",
    ] {
        let file = resource.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, "")?;
    }
    write_manifest(
        resource.join("fxmanifest.lua"),
        "shared_script {'shared/*.lua', 'shared/**/*.lua'}\nshared_script 'fault/*.lua'\nserver_script 'server/*.lua'",
    )?;
    fs::write(
        resource.join("shared/a.lua"),
        "trace = (trace or '') .. 'a'",
    )?;
    fs::write(
        resource.join("shared/b.lua"),
        "trace = (trace or '') .. 'b'",
    )?;
    fs::write(
        resource.join("shared/nested/c.lua"),
        "trace = (trace or '') .. 'c'",
    )?;
    fs::write(
        resource.join("fault/a.lua"),
        "error('expected fixture failure')",
    )?;
    fs::write(resource.join("fault/b.lua"), "fault_continued = true")?;
    fs::write(
        resource.join("server/check.lua"),
        "assert(trace == 'ababc')\nassert(fault_continued)\nfixture_verified = true",
    )?;

    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["globbed"])?;
    verify_resource_assertions(&runtime)?;
    Ok(())
}

#[test]
fn validates_resource_names_before_executing_any_scripts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("test");
    fs::create_dir(&directory)?;
    write_manifest(
        directory.join("fxmanifest.lua"),
        "server_script 'server.lua'",
    )?;
    fs::write(directory.join("server.lua"), "error('must not run')")?;
    let catalog = ResourceCatalog::discover(root.path())?;

    for (name, expected) in [
        ("missing", "unknown resource"),
        ("test", "duplicate resource"),
    ] {
        let error = start_scripts(&catalog, &["test", name])
            .err()
            .context("invalid start order was accepted")?;
        assert!(error.to_string().contains(expected), "{error:#}");
    }
    Ok(())
}

#[test]
fn large_shared_script_and_busy_glob_keep_startup_order_and_restore_vm_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("[pvp]/framework");
    fs::create_dir_all(resource.join("src/shared"))?;
    fs::create_dir_all(resource.join("src/server/systems"))?;
    write_manifest(
        resource.join("fxmanifest.lua"),
        "shared_script 'src/shared/translations.lua'\nserver_scripts {'src/server/systems/*.lua','last.lua'}",
    )?;
    let text = "szöveg".repeat(180_000);
    assert!(text.len() > MAX_SOURCE_BYTES as usize);
    fs::write(
        resource.join("src/shared/translations.lua"),
        format!("translations = {{ hu = '{text}' }}"),
    )?;
    fs::write(
        resource.join("src/server/systems/f5v3.lua"),
        r#"
        assert(#translations.hu == 1260000)
        local sum = 0
        for i = 1, 1600000 do sum = sum + i end
        result = sum
        "#,
    )?;
    fs::write(
        resource.join("last.lua"),
        r#"
        assert(result == 1280000800000)
        local chunk, message = load(translations.hu)
        assert(not chunk and message == 'Lua source exceeds the byte limit')
        fixture_verified = true
        "#,
    )?;
    let runtime = start_scripts(&ResourceCatalog::discover(root.path())?, &["framework"])?;
    verify_resource_assertions(&runtime)?;
    let resources = runtime.lifecycle.resources.borrow();
    let lua = resources[0].test_lua();
    assert!(lua.app_data_ref::<InstructionBudget>().unwrap().get() <= MAX_INSTRUCTIONS);
    let error = lua
        .load("local n = 0 for i = 1, 1600000 do n = n + i end")
        .exec()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Lua instruction budget exceeded")
    );
    Ok(())
}

#[test]
fn startup_limits_a_runaway_file_and_rejects_oversize_and_binary_scripts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("probe");
    fs::create_dir(&resource)?;
    write_manifest(
        resource.join("fxmanifest.lua"),
        "server_scripts {'large.lua','binary.lua','loop.lua','after.lua'}",
    )?;
    let mut oversized = b"oversized_ran = true".to_vec();
    oversized.resize(MAX_SCRIPT_SOURCE_BYTES as usize + 1, b' ');
    fs::write(resource.join("large.lua"), oversized)?;
    let binary = new_vm()?
        .load("binary_ran = true")
        .into_function()?
        .dump(false);
    fs::write(resource.join("binary.lua"), binary)?;
    fs::write(
        resource.join("loop.lua"),
        "entered = true while true do end",
    )?;
    fs::write(
        resource.join("after.lua"),
        "assert(entered and not oversized_ran and not binary_ran) fixture_verified = true",
    )?;
    let runtime = start_scripts(&ResourceCatalog::discover(root.path())?, &["probe"])?;
    verify_resource_assertions(&runtime)
}

#[test]
fn continues_with_later_scripts_after_a_lua_failure() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("broken");
    fs::create_dir(&directory)?;
    write_manifest(
        directory.join("fxmanifest.lua"),
        "server_scripts {'first.lua', 'second.lua'}",
    )?;
    fs::write(directory.join("first.lua"), "error('first script failed')")?;
    fs::write(directory.join("second.lua"), "second_ran = true")?;
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["broken"])?;
    assert!(
        runtime.lifecycle.resources.borrow()[0]
            .test_lua()
            .globals()
            .get::<bool>("second_ran")?
    );
    Ok(())
}
