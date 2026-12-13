mod administration;
mod arguments;
mod blips;
pub(super) mod build_tasks;
pub(super) mod colshapes;
pub(super) mod console_output;
pub(super) mod convar_listeners;
pub(super) mod convars;
mod deprecated_commerce;
mod entities;
mod entity_creation;
mod entity_rpc;
pub(super) mod events;
pub(super) mod http;
mod invoke;
pub(super) mod kvp;
pub(super) mod outbound_http;
mod passwords;
mod player_rpc;
pub(super) mod players;
mod profiler;
pub(super) mod references;
mod resource_files;
pub(super) mod resource_scan;
mod resources;
mod runtime;
#[cfg(test)]
mod script_host_tests;
pub(super) mod stack_trace;
pub(super) mod state_bags;
mod structured_trace;
pub(super) mod vectors;

use std::{collections::BTreeMap, rc::Rc};

use mlua::{Lua, Table};

use super::ScriptResources;
use crate::config::SharedStartupState;

pub(super) use invoke::{node_bindings, supports_hash};

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
    kvp_store: Rc<kvp::KvpStore>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    let hash_text = runtime::register(lua, &globals)?;
    profiler::register(lua, &globals, resource, &state)?;
    let writes = convars::Writes::new(
        state.clone(),
        resource,
        Rc::clone(&resources.convar_listeners),
        Rc::clone(&resources.references),
    );
    let (direct, float_word) = convars::register(lua, &globals, writes)?;
    passwords::register(lua, &globals)?;
    deprecated_commerce::register(lua, &globals)?;
    events::register(
        lua,
        &globals,
        resource,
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
    let register_asset = resource_files::register(
        lua,
        &globals,
        resource,
        Rc::clone(&resources),
        write_permissions,
    )?;
    kvp::register(lua, &globals, resource, kvp_store)?;
    let stack_trace_raw = stack_trace::register(lua, &globals)?;
    let structured_trace_raw = structured_trace::register(lua, &globals, resource)?;
    direct.raw_set(0x98ef_f6f1_i64, hash_text)?;
    direct.raw_set(0x4039_b485_i64, resource_state)?;
    let definition = resources.exact(resource).expect("registered resource");
    let manifest = &definition.definition.metadata;
    let reference_helpers = references::register(
        lua,
        &globals,
        resource,
        manifest.entries(b"server_export"),
        &resources.references,
    )?;
    let [(_, get_reference), ..] = &reference_helpers;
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
    let citizen: Table = globals.raw_get("Citizen")?;
    deprecated_commerce::register_wrappers(lua, &globals, &citizen)?;
    entity_rpc::register_plate_wrapper(lua, &globals, &citizen)?;
    entity_rpc::register_animation_wrappers(lua, &globals, &citizen)?;
    entity_rpc::register_hash_argument_wrappers(lua, &globals, &citizen)?;
    for (name, helper) in reference_helpers {
        citizen.raw_set(name, helper)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs};

    use anyhow::{Context, Result, ensure};
    use mlua::{Function, Value};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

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
                    hash_bindings.insert(name.to_owned());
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
        let bindings = |document: &str, marker: &str| -> Result<BTreeSet<String>> {
            let mut checklist = document.lines();
            ensure!(
                checklist.any(|line| line == "## Native-by-native checklist"),
                "native checklist section is missing"
            );
            let mut names = BTreeSet::new();
            for name in checklist
                .take_while(|line| *line != "### Lua aliases")
                .filter_map(|line| {
                    line.strip_prefix(marker)?
                        .strip_prefix('`')?
                        .strip_suffix('`')
                })
            {
                ensure!(names.insert(name.to_owned()), "duplicate native: {name}");
            }
            Ok(names)
        };
        let checked = bindings(include_str!("../../DONE.md"), "- [x] ")?;
        let pending = bindings(include_str!("../../TODO.md"), "- [ ] ")?;
        ensure!(
            checked.is_disjoint(&pending),
            "native listed in TODO and DONE"
        );
        let listed = checked
            .union(&pending)
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        ensure!(
            listed == inventory,
            "missing inventory names: {:?}; unknown names: {:?}",
            inventory.difference(&listed).collect::<Vec<_>>(),
            listed.difference(&inventory).collect::<Vec<_>>()
        );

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
            ._lua
            .globals();
        let mut registered = BTreeSet::new();
        for name in inventory {
            if matches!(globals.get::<Value>(name)?, Value::Function(_)) {
                registered.insert(name.to_owned());
            }
        }
        ensure!(
            checked == registered,
            "checked but missing startup functions: {:?}\nregistered but unchecked startup functions: {:?}",
            checked.difference(&registered).collect::<Vec<_>>(),
            registered.difference(&checked).collect::<Vec<_>>()
        );
        ensure!(
            registered == hash_bindings,
            "named only: {:?}, hash only: {:?}",
            registered.difference(&hash_bindings).collect::<Vec<_>>(),
            hash_bindings.difference(&registered).collect::<Vec<_>>()
        );
        for (alias, name) in aliases {
            let canonical: Function = globals
                .raw_get(name)
                .with_context(|| format!("canonical binding {name} is missing"))?;
            let exported: Function = globals
                .raw_get(alias)
                .with_context(|| format!("native alias {alias} is missing"))?;
            ensure!(
                exported.to_pointer() == canonical.to_pointer(),
                "native alias {alias} does not resolve to {name}"
            );
        }
        Ok(())
    }
}
