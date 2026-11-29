mod manifest;
mod natives;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, StdLib, Table, Value, VmState, chunk::ChunkMode,
};

use crate::resources::ResourceCatalog;

const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
const MAX_LUA_MEMORY: usize = 16 * 1024 * 1024;
const MAX_INSTRUCTIONS: u32 = 1_000_000;
const HOOK_INTERVAL: u32 = 1_000;

pub(crate) struct ScriptRuntime {
    resources: Vec<StartedResource>,
}

struct StartedResource {
    name: String,
    _lua: Lua,
}

type ResourceStates = HashMap<String, Cell<ResourceState>>;

#[derive(Clone, Copy)]
enum ResourceState {
    Stopped,
    Starting,
    Started,
}

impl ResourceState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Started => "started",
        }
    }
}

impl ScriptRuntime {
    pub(crate) fn start(catalog: &ResourceCatalog, requested: &[String]) -> Result<Self> {
        if requested.is_empty() {
            return Ok(Self {
                resources: Vec::new(),
            });
        }

        let mut seen = HashSet::new();
        let mut manifests = Vec::with_capacity(requested.len());
        for name in requested {
            ensure!(
                seen.insert(name.as_str()),
                "start_resources contains duplicate resource {name:?}"
            );
            let path = catalog
                .manifest(name)
                .with_context(|| format!("start_resources refers to unknown resource {name:?}"))?;
            manifests.push((name, path));
        }

        let states: Rc<ResourceStates> = Rc::new(
            catalog
                .names()
                .map(|name| (name.to_owned(), Cell::new(ResourceState::Stopped)))
                .collect(),
        );
        let mut resources = Vec::with_capacity(manifests.len());
        for (name, path) in manifests {
            let state = &states[name.as_str()];
            state.set(ResourceState::Starting);
            let lua = start_resource(name, path, Rc::clone(&states))
                .with_context(|| format!("could not start resource {name:?}"))?;
            state.set(ResourceState::Started);
            resources.push(StartedResource {
                name: name.clone(),
                _lua: lua,
            });
        }
        Ok(Self { resources })
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.resources.iter().map(|resource| resource.name.as_str())
    }
}

fn start_resource(name: &str, path: &Path, states: Rc<ResourceStates>) -> Result<Lua> {
    let root = path
        .parent()
        .context("manifest has no resource directory")?
        .canonicalize()
        .with_context(|| {
            format!(
                "could not resolve resource directory for {}",
                path.display()
            )
        })?;
    let path = resolve_file(&root, path)?;
    let scripts = manifest::read(&path)?;

    let lua = new_vm()?;
    natives::register(&lua, name, states)?;
    for script in scripts {
        let file = resolve_file(&root, &root.join(script))?;
        exec_file(&lua, &file)?;
    }
    Ok(lua)
}

fn resolve_file(root: &Path, path: &Path) -> Result<PathBuf> {
    let resolved = path
        .canonicalize()
        .with_context(|| format!("could not resolve Lua file {}", path.display()))?;
    ensure!(
        resolved.starts_with(root),
        "Lua file {} is outside the resource directory",
        path.display()
    );
    Ok(resolved)
}

fn new_vm() -> Result<Lua> {
    let libraries = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8;
    let lua = Lua::new_with(libraries, LuaOptions::default())?;
    lua.set_memory_limit(MAX_LUA_MEMORY)?;
    let globals = lua.globals();
    // Protected calls could catch the instruction hook's error and keep executing.
    for key in ["dofile", "loadfile", "load", "pcall", "xpcall"] {
        globals.raw_set(key, Value::Nil)?;
    }

    // Lua pauses instruction hooks when running garbage-collection finalizers.
    let set_metatable: Function = globals.raw_get("setmetatable")?;
    globals.raw_set(
        "setmetatable",
        lua.create_function(move |_, (object, metatable): (Table, Option<Table>)| {
            if let Some(table) = &metatable
                && !matches!(table.raw_get::<Value>("__gc")?, Value::Nil)
            {
                return Err(mlua::Error::runtime("Lua table finalizers are disabled"));
            }
            set_metatable.call::<Table>((object, metatable))
        })?,
    )?;

    let remaining = Cell::new(MAX_INSTRUCTIONS);
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
        move |_, _| {
            let budget = remaining.get().saturating_sub(HOOK_INTERVAL);
            remaining.set(budget);
            if budget == 0 {
                return Err(mlua::Error::runtime("Lua instruction budget exceeded"));
            }
            Ok(VmState::Continue)
        },
    )?;
    Ok(lua)
}

fn exec_file(lua: &Lua, path: &Path) -> Result<()> {
    let metadata = fs::metadata(path)
        .with_context(|| format!("could not inspect Lua file {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "Lua source {} is not a regular file",
        path.display()
    );
    let file =
        File::open(path).with_context(|| format!("could not open Lua file {}", path.display()))?;
    let mut source = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut source)
        .with_context(|| format!("could not read Lua file {}", path.display()))?;
    ensure!(
        source.len() as u64 <= MAX_SOURCE_BYTES,
        "Lua source {} exceeds {MAX_SOURCE_BYTES} bytes",
        path.display()
    );

    lua.load(source)
        .set_name(format!("@{}", path.display()))
        .set_mode(ChunkMode::Text)
        .exec()
        .with_context(|| format!("could not execute Lua file {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_in_configured_order_with_separate_manifest_and_resource_vms() -> Result<()> {
        let root = tempfile::tempdir()?;
        let first = root.path().join("first");
        fs::create_dir_all(first.join("scripts"))?;
        fs::write(
            first.join("fxmanifest.lua"),
            "fx_version 'cerulean'
game 'gta5'
manifest_only = true
shared_script 'scripts/shared.lua'
server_scripts {'scripts/server.lua', 'scripts/check.lua'}",
        )?;
        fs::write(
            first.join("scripts/shared.lua"),
            "assert(manifest_only == nil)
assert(GetCurrentResourceName() == 'first')
assert(IsDuplicityVersion() == 1)
assert(GetGameName() == 'fxserver')
assert(GetHashKey('ADDER') == -1216765807)
sequence = 'shared'",
        )?;
        fs::write(
            first.join("scripts/server.lua"),
            "assert(sequence == 'shared')
sequence = 'server'",
        )?;
        fs::write(
            first.join("scripts/check.lua"),
            "assert(sequence == 'server')",
        )?;
        let second = root.path().join("second");
        fs::create_dir(&second)?;
        fs::write(second.join("__resource.lua"), "server_script 'server.lua'")?;
        fs::write(
            second.join("server.lua"),
            "assert(GetCurrentResourceName() == 'second')
assert(sequence == nil)
assert(io == nil and os == nil and package == nil and debug == nil)
assert(load == nil and dofile == nil and loadfile == nil and coroutine == nil)",
        )?;

        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = ScriptRuntime::start(&catalog, &["second".into(), "first".into()])?;

        assert!(runtime.names().eq(["second", "first"]));
        assert!(
            ScriptRuntime::start(&catalog, &[])?
                .names()
                .next()
                .is_none()
        );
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
assert(GetResourceState('second') == 'stopped')
assert(GetResourceState('idle') == 'stopped')
assert(GetResourceState('unknown') == 'missing')
"#,
            ),
            (
                "second",
                r#"
assert(GetResourceState('first') == 'started')
assert(GetResourceState('second') == 'starting')
assert(GetResourceState('idle') == 'stopped')
"#,
            ),
        ] {
            let directory = root.path().join(name);
            fs::create_dir(&directory)?;
            fs::write(
                directory.join("fxmanifest.lua"),
                "server_script 'server.lua'",
            )?;
            fs::write(directory.join("server.lua"), script)?;
        }
        let idle = root.path().join("idle");
        fs::create_dir(&idle)?;
        fs::write(idle.join("fxmanifest.lua"), "")?;

        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = ScriptRuntime::start(&catalog, &["first".into(), "second".into()])?;
        runtime.resources[0]
            ._lua
            .load("assert(GetResourceState('second') == 'started')")
            .exec()?;
        Ok(())
    }

    #[test]
    fn validates_resource_names_before_executing_any_scripts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("test");
        fs::create_dir(&directory)?;
        fs::write(directory.join("fxmanifest.lua"), "error('must not run')")?;
        let catalog = ResourceCatalog::discover(root.path())?;

        for (name, expected) in [
            ("missing", "unknown resource"),
            ("test", "duplicate resource"),
        ] {
            let error = ScriptRuntime::start(&catalog, &["test".into(), name.into()])
                .err()
                .context("invalid start order was accepted")?;
            assert!(error.to_string().contains(expected), "{error:#}");
        }
        Ok(())
    }

    #[test]
    fn allows_table_metatables_without_finalizers() -> Result<()> {
        let lua = new_vm()?;
        lua.load("assert(setmetatable({}, {__index = { value = 42 }}).value == 42)")
            .exec()?;

        let error = lua
            .load("setmetatable({}, { __gc = function() end })")
            .exec()
            .expect_err("the restricted VM must reject table finalizers");
        assert!(
            error
                .to_string()
                .contains("Lua table finalizers are disabled")
        );
        Ok(())
    }

    #[test]
    fn stops_resource_scripts_that_exhaust_the_instruction_budget() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("loop");
        fs::create_dir(&directory)?;
        fs::write(
            directory.join("fxmanifest.lua"),
            "server_script 'server.lua'",
        )?;
        fs::write(directory.join("server.lua"), "while true do end")?;
        let catalog = ResourceCatalog::discover(root.path())?;

        let error = ScriptRuntime::start(&catalog, &["loop".into()])
            .err()
            .context("infinite Lua script was accepted")?;
        assert!(
            format!("{error:#}").contains("Lua instruction budget exceeded"),
            "{error:#}"
        );
        Ok(())
    }
}
