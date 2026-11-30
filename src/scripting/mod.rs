mod manifest;
mod natives;

use std::{
    cell::{Cell, OnceCell},
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, LuaString, StdLib, Table, Value, VmState,
    chunk::ChunkMode,
};

use crate::{config::ServerConfig, resources::ResourceCatalog};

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

struct ScriptResources {
    states: HashMap<Rc<str>, ResourceStatus>,
    manifests: HashMap<String, PathBuf>,
    metadata: std::cell::RefCell<HashMap<String, Rc<manifest::Metadata>>>,
    names: Vec<Rc<str>>,
    has_snapshot: Cell<bool>,
}

impl ScriptResources {
    fn new(catalog: &ResourceCatalog) -> Self {
        let names: Vec<Rc<str>> = catalog.names().map(Rc::from).collect();
        let states = names
            .iter()
            .map(|name| (Rc::clone(name), ResourceStatus::new()))
            .collect();
        Self {
            states,
            manifests: names
                .iter()
                .filter_map(|name| {
                    catalog
                        .manifest(name)
                        .map(|path| (name.to_string(), path.to_path_buf()))
                })
                .collect(),
            metadata: std::cell::RefCell::new(HashMap::new()),
            names,
            has_snapshot: Cell::new(false),
        }
    }

    fn metadata(&self, name: &str) -> anyhow::Result<Option<Rc<manifest::Metadata>>> {
        if let Some(metadata) = self.metadata.borrow().get(name) {
            return Ok(Some(Rc::clone(metadata)));
        }
        let Some(path) = self.manifests.get(name) else {
            return Ok(None);
        };
        let (_, path) = resolve_manifest(path)?;
        let metadata = Rc::new(manifest::read_metadata(&path)?);
        self.metadata
            .borrow_mut()
            .insert(name.to_owned(), Rc::clone(&metadata));
        Ok(Some(metadata))
    }

    fn snapshot_count(&self) -> i32 {
        // The catalog is fixed for this runtime, so refreshing reuses the same names.
        self.has_snapshot.set(true);
        self.names.len() as i32
    }

    fn snapshot_name(&self, index: usize) -> Option<&str> {
        if !self.has_snapshot.get() {
            return None;
        }
        self.names.get(index).map(Rc::as_ref)
    }
}

struct ResourceStatus {
    state: Cell<ResourceState>,
    own_lua_state: OnceCell<Box<OwnLuaState>>,
}

struct OwnLuaState {
    slot: Table,
    names: [LuaString; 3],
}

impl ResourceStatus {
    fn new() -> Self {
        Self {
            state: Cell::new(ResourceState::Stopped),
            own_lua_state: OnceCell::new(),
        }
    }

    fn bind_own_lua_slot(&self, lua: &Lua) -> mlua::Result<Table> {
        let [stopped, starting, started] = ResourceState::NAMES;
        let names = [
            lua.create_string(stopped)?,
            lua.create_string(starting)?,
            lua.create_string(started)?,
        ];
        let slot = lua.create_sequence_from([&names[self.state.get() as usize]])?;
        self.own_lua_state
            .set(Box::new(OwnLuaState {
                slot: slot.clone(),
                names,
            }))
            .map_err(|_| mlua::Error::runtime("resource already has a Lua state slot"))?;
        Ok(slot)
    }

    fn set(&self, state: ResourceState) -> mlua::Result<()> {
        if let Some(own) = self.own_lua_state.get() {
            // The prepared slot and string handles need no Lua allocation here.
            own.slot.raw_set(1, &own.names[state as usize])?;
        }
        self.state.set(state);
        Ok(())
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum ResourceState {
    Stopped,
    Starting,
    Started,
}

impl ResourceState {
    const NAMES: [&str; 3] = ["stopped", "starting", "started"];

    fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

impl ScriptRuntime {
    pub(crate) fn start(catalog: &ResourceCatalog, config: &ServerConfig) -> Result<Self> {
        let requested = &config.start_resources;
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

        let script_resources = Rc::new(ScriptResources::new(catalog));
        let convars = Rc::new(config.startup_convars());
        let mut resources = Vec::with_capacity(manifests.len());
        for (name, path) in manifests {
            let state = &script_resources.states[name.as_str()];
            state.set(ResourceState::Starting)?;
            let lua = start_resource(
                name,
                path,
                Rc::clone(&script_resources),
                Rc::clone(&convars),
            )
            .with_context(|| format!("could not start resource {name:?}"))?;
            state.set(ResourceState::Started)?;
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

fn start_resource(
    name: &str,
    path: &Path,
    resources: Rc<ScriptResources>,
    convars: Rc<HashMap<String, String>>,
) -> Result<Lua> {
    let (root, path) = resolve_manifest(path)?;
    let manifest = manifest::read(&path)?;
    resources
        .metadata
        .borrow_mut()
        .insert(name.to_owned(), Rc::new(manifest.metadata));

    let lua = new_vm()?;
    natives::register(&lua, name, resources, convars)?;
    for script in manifest.scripts {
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

fn resolve_manifest(path: &Path) -> Result<(PathBuf, PathBuf)> {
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
    Ok((root, path))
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

    fn start_scripts(catalog: &ResourceCatalog, requested: &[&str]) -> Result<ScriptRuntime> {
        let mut config = ServerConfig::default();
        config
            .start_resources
            .extend(requested.iter().map(|&name| name.to_owned()));
        ScriptRuntime::start(catalog, &config)
    }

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
            fs::write(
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
assert(GetConvar('PATH', 'unset') == 'unset')
"#,
            )?;
        }

        let config = ServerConfig::load(&config_path)?;
        let catalog = ResourceCatalog::discover(&config.resources_dir)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        assert!(runtime.names().eq(["first", "second"]));
        Ok(())
    }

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
        let runtime = start_scripts(&catalog, &["second", "first"])?;

        assert!(runtime.names().eq(["second", "first"]));
        assert!(start_scripts(&catalog, &[])?.names().next().is_none());
        Ok(())
    }

    #[test]
    fn exposes_loaded_resource_metadata_and_zero_based_values() -> Result<()> {
        let root = tempfile::tempdir()?;
        let resource = root.path().join("first");
        fs::create_dir(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "author 'Ada'\nauthor 'Grace'\nserver_script 'server.lua'\ncustom 'custom'\nvalue 'prefix\\0suffix'\nbinary '\\255'",
        )?;
        let stopped = root.path().join("stopped");
        fs::create_dir(&stopped)?;
        fs::write(
            stopped.join("fxmanifest.lua"),
            "custom 'available while stopped'",
        )?;
        fs::write(
            resource.join("server.lua"),
            "assert(GetNumResourceMetadata('first', 'author') == 2)\n\
             assert(GetResourceMetadata('first', 'author', 0) == 'Ada')\n\
             assert(GetResourceMetadata('first', 'author', 1) == 'Grace')\n\
             assert(GetResourceMetadata('first', 'author', 2) == nil)\n\
             assert(GetResourceMetadata('first', 'AUTHOR', 0) == nil)\n\
             assert(GetResourceMetadata('first', 'author\\0suffix', false) == 'Ada')\n\
             assert(GetNumResourceMetadata('missing', 'author') == 0)\n\
             assert(GetResourceMetadata('stopped', 'custom', 0) == 'available while stopped')\n\
             assert(GetResourceMetadata('first', 'custom', 0) == 'custom')\n\
             assert(GetResourceMetadata('first', 'value', 0) == 'prefix')\n\
             assert(string.byte(GetResourceMetadata('first', 'binary', 0)) == 255)\n\
             assert(GetResourceMetadata(1, 'author', 0) == nil)",
        )?;

        let catalog = ResourceCatalog::discover(root.path())?;
        start_scripts(&catalog, &["first"])?;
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
        for name in ["idle", "17", "true"] {
            let directory = root.path().join(name);
            fs::create_dir(&directory)?;
            fs::write(directory.join("fxmanifest.lua"), "")?;
        }

        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = start_scripts(&catalog, &["first", "second"])?;
        let lua = &runtime.resources[0]._lua;
        lua.load(
            "assert(GetResourceState('first') == 'started')\n\
             assert(GetResourceState('second') == 'started')",
        )
        .exec()?;
        for invalid in ["", "nil", "false", "0", "-0.0"] {
            let error = lua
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
"#,
            ),
            (
                "second",
                r#"
for index, name in ipairs({'first', 'idle', 'second'}) do
    assert(GetResourceByFindIndex(index - 1) == name)
end
assert(GetResourceState('idle') == 'stopped')
assert(GetResourceByFindIndex(nil) == 'first')
assert(GetResourceByFindIndex(false) == 'first')
assert(GetResourceByFindIndex(true) == 'idle')
assert(GetResourceByFindIndex(0.0) == 'first')
assert(GetResourceByFindIndex(-0.0) == nil)
assert(GetResourceByFindIndex(1.0) == nil)
assert(GetResourceByFindIndex('1') == nil)
assert(GetResourceByFindIndex(0x100000001) == 'idle')
assert(GetResourceByFindIndex({__data = 2}) == 'second')
assert(GetResourceByFindIndex(setmetatable({}, {__data = function() return 1 end})) == 'idle')
assert(GetResourceByFindIndex(-1) == nil)
assert(GetResourceByFindIndex(3) == nil)
assert(GetResourceByFindIndex(math.maxinteger) == nil)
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
        start_scripts(&catalog, &["first", "second"])?;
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
            let error = start_scripts(&catalog, &["test", name])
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

        let error = start_scripts(&catalog, &["loop"])
            .err()
            .context("infinite Lua script was accepted")?;
        assert!(
            format!("{error:#}").contains("Lua instruction budget exceeded"),
            "{error:#}"
        );
        Ok(())
    }
}
