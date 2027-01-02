mod administration;
mod arguments;
mod blips;
pub(super) mod build_tasks;
pub(super) mod colshapes;
pub(super) mod console_output;
pub(super) mod convar_listeners;
pub(super) mod convars;
mod decoy;
mod deprecated_commerce;
mod entities;
mod entity_creation;
mod entity_rpc;
pub(super) mod events;
pub(super) mod http;
mod invoke;
pub(super) mod kvp;
pub(super) mod lazy;
mod nearby;
pub(super) mod oal;
pub(super) mod outbound_http;
pub(super) mod passwords;
mod player_rpc;
pub(super) mod players;
mod profiler;
pub(super) mod references;
pub(super) mod resource_files;
pub(super) mod resource_scan;
mod resources;
mod runtime;
#[cfg(test)]
mod script_host_tests;
mod server_access;
pub(super) mod stack_trace;
pub(super) mod state_bags;
mod structured_trace;
mod text_queries;
mod unlisted;
pub(super) mod vectors;

use std::rc::Rc;

use mlua::{Lua, Table};

use super::ScriptResources;
use crate::config::SharedStartupState;

pub(super) use invoke::{
    bindings as native_signatures, node_bindings, supports_hash, wrapper_source,
};

#[cfg(test)]
pub(super) fn register_events(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    refs: &Rc<references::References>,
    bus: &Rc<events::Events>,
) -> mlua::Result<()> {
    references::register(lua, globals, resource, refs)?;
    let state = crate::config::StartupState::new(&crate::config::ServerConfig::default());
    events::register(lua, globals, bus, None, state)
}

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    kvp_store: Rc<kvp::KvpStore>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    globals.raw_set("Citizen", lua.create_table()?)?;
    let hash_text = runtime::register(lua, &globals)?;
    profiler::register(lua, &globals, resource, &state)?;
    let writes = convars::Writes::new(
        state.clone(),
        resource,
        Rc::clone(&resources.convar_listeners),
    );
    let (mut direct, float_word) = convars::register(lua, &globals, writes)?;
    passwords::register(lua, &globals)?;
    server_access::register(lua, &globals, &resources.players, &state)?;
    deprecated_commerce::register(lua, &globals)?;
    events::register(
        lua,
        &globals,
        &resources.events,
        resources.server_events.clone(),
        state.clone(),
    )?;
    let resource_state = resources::register(lua, &globals, resource, Rc::clone(&resources))?;
    let resource_tick =
        resources::register_schedule_tick(lua, &globals, Rc::clone(&resources), state)?;
    let polygon_raw = colshapes::register(lua, &globals, &resources.shapes, resource)?;
    players::register(lua, &globals, &resources.players)?;
    players::register_sync(lua, &globals, &resources.world)?;
    players::register_wanted(lua, &globals, &resources.world)?;
    players::register_decoy(lua, &globals, &resources)?;
    nearby::register(lua, &globals, &resources)?;
    let mut raw_bindings = entities::register(lua, &globals, &resources, resource)?;
    raw_bindings.extend(players::register_administration(
        lua, &globals, &resources, resource,
    )?);
    raw_bindings.extend(player_rpc::register(
        lua,
        &globals,
        resource,
        &resources.players,
        resources.server_events.as_ref(),
    )?);
    raw_bindings.extend(outbound_http::register(
        lua,
        &globals,
        resource,
        &resources.outbound_http,
        &resources.outbound_reply,
    )?);
    let register_asset = resource_files::register(lua, &globals, resource, Rc::clone(&resources))?;
    raw_bindings.extend(unlisted::register(
        lua,
        resource,
        &resources,
        Rc::clone(&kvp_store),
    )?);
    kvp::register(lua, &globals, resource, kvp_store)?;
    let stack_trace_raw = stack_trace::register(lua, &globals)?;
    let structured_trace_raw = structured_trace::register(lua, &globals, resource)?;
    direct.extend([(0x98ef_f6f1, hash_text), (0x4039_b485, resource_state)]);
    let get_reference = &references::register(lua, &globals, resource, &resources.references)?;
    let scan_raw = resource_scan::register(
        lua,
        &globals,
        Rc::clone(&resources.resource_scans),
        Rc::clone(&resources.references),
        get_reference,
    )?;
    let (register_command_raw, register_console_raw) =
        administration::register(lua, &globals, resource, &resources, get_reference)?;
    let http_raw = http::register(
        lua,
        &globals,
        resource,
        &resources.http,
        &resources.references,
        get_reference,
    )?;
    let add_bag_handler_raw = state_bags::register(
        lua,
        &globals,
        resource,
        &resources.state_bags,
        get_reference,
    )?;
    let build_factory_raw = build_tasks::register(
        lua,
        &globals,
        resource,
        &resources.references,
        get_reference,
    )?;
    vectors::register(lua)?;
    let add_listener_raw = convar_listeners::register(
        lua,
        &globals,
        resource,
        get_reference.clone(),
        &resources.convar_listeners,
        &resources.references,
    )?;
    raw_bindings.extend(resources::register_lifecycle(
        lua, &globals, resource, &resources,
    )?);
    raw_bindings.extend([
        (resource_files::REGISTER_ASSET, register_asset),
        (0x1b05_5f04, polygon_raw),
        (0xd70c_3bca, stack_trace_raw),
        (resources::TICK_HASH, resource_tick),
        (structured_trace::HASH, structured_trace_raw),
        (resource_scan::HASH, scan_raw),
        (convar_listeners::ADD_HASH, add_listener_raw),
        (build_tasks::HASH, build_factory_raw),
        (administration::REGISTER, register_command_raw),
        (administration::CONSOLE_LISTENER, register_console_raw),
        (http::HASH, http_raw),
        (state_bags::ADD_HANDLER, add_bag_handler_raw),
    ]);
    invoke::register(lua, &globals, &direct, float_word, &raw_bindings)?;
    super::builtin::COORDINATES
        .load(lua)?
        .call::<()>(arguments::string_argument(lua)?)?;
    let citizen: Table = globals.raw_get("Citizen")?;
    citizen.raw_set("Trace", globals.raw_get::<mlua::Function>("RconPrint")?)?;
    deprecated_commerce::register_wrappers(lua, &globals, &citizen)?;
    entity_rpc::register_plate_wrapper(lua, &globals, &citizen)?;
    entity_rpc::register_animation_wrappers(lua, &globals, &citizen)?;
    entity_rpc::register_hash_argument_wrappers(lua, &globals, &citizen)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs};

    use anyhow::{Context, Result, ensure};
    use mlua::{Function, Value};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    #[test]
    fn player_query_bytecode_keeps_native_names_and_separate_resource_vms() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut config = ServerConfig::default();
        for name in ["first", "second"] {
            let root = directory.path().join(name);
            fs::create_dir(&root)?;
            fs::write(
                root.join("fxmanifest.lua"),
                "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\nserver_only 'yes'",
            )?;
            fs::write(
                root.join("probe.lua"),
                r#"
assert(collectgarbage("isrunning"))
local calls = 0
local id = setmetatable({}, {__tostring = function()
    calls = calls + 1
    return "17"
end})
assert(GetPlayerPing(id) == 0 and calls == 1)
assert(Citizen.InvokeNative(0xff1290d4, "17", Citizen.ResultAsInteger()) == 0)
local ok, message = pcall(GetPlayerPing, 0)
assert(not ok and message == "native 00000000ff1290d4: Argument at index 0 was null.")
owner = GetCurrentResourceName()
"#,
            )?;
            config.start_resources.push(name.into());
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resources = runtime.lifecycle.resources.borrow();
        assert_eq!(resources.len(), 2);
        for resource in resources.iter() {
            let globals = resource.test_lua().globals();
            assert_eq!(globals.raw_get::<String>("owner")?, resource.name.as_ref());
            for name in ["GetPlayerPing", "GetPlayerGuid", "GetPlayerEndpoint"] {
                let info = globals.get::<Function>(name)?.info();
                assert_eq!(info.source, Some(format!("@{name}.lua")));
                assert_eq!(info.what, "Lua");
                assert_eq!(info.num_upvalues, 1);
            }
        }
        Ok(())
    }

    #[test]
    fn startup_native_bindings_match_the_canonical_checklist() -> Result<()> {
        let mut aliases = Vec::new();
        let mut hash_bindings = BTreeSet::new();
        let inventory = include_str!("../../docs/server-native-inventory.csv")
            .lines()
            .skip(1)
            .map(|row| {
                let mut fields = row.split(',');
                let name = fields.next().context("missing native name")?;
                let hash = fields.next().context("missing native hash")?;
                if super::supports_hash(u64::from_str_radix(hash.trim_start_matches("0x"), 16)?) {
                    hash_bindings.insert(name);
                }
                let exported_aliases = fields.next().context("missing native alias field")?;
                aliases.extend(
                    exported_aliases
                        .split('|')
                        .filter(|alias| !alias.is_empty())
                        .map(|alias| (alias, name)),
                );
                Ok(name)
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let directory = tempfile::tempdir()?;
        let resources = directory.path().join("resources");
        let probe = resources.join("native_checklist_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(probe.join("probe.lua"), "")?;
        let mut config = ServerConfig::default();
        config.start_resources.push("native_checklist_probe".into());
        let catalog = ResourceCatalog::discover(&resources)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let globals = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("native checklist probe resource did not start")?
            .test_lua()
            .globals();
        let mut registered = BTreeSet::new();
        for &name in &inventory {
            if matches!(globals.get::<Value>(name)?, Value::Function(_)) {
                registered.insert(name);
            }
        }
        ensure!(
            registered == inventory,
            "missing names: {:?}",
            inventory.difference(&registered).collect::<Vec<_>>()
        );
        ensure!(
            registered == hash_bindings,
            "named only: {:?}, hash only: {:?}",
            registered.difference(&hash_bindings).collect::<Vec<_>>(),
            hash_bindings.difference(&registered).collect::<Vec<_>>()
        );
        for (alias, name) in aliases {
            let wrapped = |name: &str| -> Result<_> {
                let wrapper: Function = globals
                    .get(name)
                    .with_context(|| format!("native {name} is missing"))?;
                ensure!(wrapper.info().source == Some(format!("@{name}.lua")));
                super::wrapper_source(name.as_bytes()).context("native source")
            };
            ensure!(
                wrapped(alias)? != wrapped(name)?,
                "native alias {alias} replaces {name}"
            );
        }
        Ok(())
    }
}
