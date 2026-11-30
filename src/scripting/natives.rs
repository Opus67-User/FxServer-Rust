mod arguments;
mod convars;
mod resource_files;
mod resources;
mod runtime;

use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use mlua::Lua;

use super::ScriptResources;

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    variables: Rc<HashMap<String, String>>,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;
    convars::register(lua, &globals, variables)?;
    resources::register(lua, &globals, resource, Rc::clone(&resources))?;
    resource_files::register(lua, &globals, resource, resources, write_permissions)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs};

    use anyhow::{Context, Result, ensure};
    use mlua::Value;

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    #[test]
    fn startup_native_bindings_match_the_canonical_checklist() -> Result<()> {
        let inventory = include_str!("../../docs/server-native-inventory.csv")
            .lines()
            .skip(1)
            .map(|row| {
                row.split_once(',')
                    .map(|(name, _)| name)
                    .context("invalid native inventory row")
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let mut checklist = include_str!("../../TODO.md").lines();
        ensure!(
            checklist.any(|line| line == "## Native-by-native checklist"),
            "native checklist section is missing"
        );
        let checked = checklist
            .take_while(|line| *line != "### Lua aliases")
            .filter_map(|line| line.strip_prefix("- [x] `")?.strip_suffix('`'))
            .collect::<BTreeSet<_>>();
        ensure!(
            checked.is_subset(&inventory),
            "checked names absent from the canonical inventory: {:?}",
            checked.difference(&inventory).collect::<Vec<_>>()
        );

        let directory = tempfile::tempdir()?;
        let resources = directory.path().join("resources");
        let probe = resources.join("native_checklist_probe");
        fs::create_dir_all(&probe)?;
        fs::write(probe.join("fxmanifest.lua"), "server_script 'probe.lua'")?;
        fs::write(probe.join("probe.lua"), "")?;
        let mut config = ServerConfig::default();
        config.start_resources.push("native_checklist_probe".into());
        let catalog = ResourceCatalog::discover(&resources)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let globals = runtime
            .resources
            .first()
            .context("native checklist probe resource did not start")?
            ._lua
            .globals();
        let mut registered = BTreeSet::new();
        for name in inventory {
            if matches!(globals.get::<Value>(name)?, Value::Function(_)) {
                registered.insert(name);
            }
        }
        ensure!(
            checked == registered,
            "checked but missing startup functions: {:?}\nregistered but unchecked startup functions: {:?}",
            checked.difference(&registered).collect::<Vec<_>>(),
            registered.difference(&checked).collect::<Vec<_>>()
        );
        Ok(())
    }
}
