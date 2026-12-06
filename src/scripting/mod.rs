pub(crate) mod manifest;
mod messagepack;
mod natives;
mod scheduler;

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use anyhow::{Context, Result, ensure};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, LuaString, StdLib, Table, Value, VmState,
    chunk::ChunkMode,
};

use crate::{
    config::{ServerConfig, SharedStartupState},
    resources::{ResourceCatalog, ResourceDefinition},
    server::Sessions,
};

use self::natives::{
    colshapes::Shapes, convar_listeners::Listeners, events::Events, kvp::KvpStore,
    players::Players, references::References,
};

const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
const MAX_LUA_MEMORY: usize = 16 * 1024 * 1024;
const MAX_INSTRUCTIONS: u32 = 1_000_000;
const HOOK_INTERVAL: u32 = 1_000;

struct InstructionBudget(Cell<u32>);

pub(crate) struct ScriptRuntime {
    resources: Vec<StartedResource>,
}

struct StartedResource {
    name: String,
    _lua: Lua,
}

struct ScriptResources {
    entries: HashMap<Rc<str>, ScriptResource>,
    providers: HashMap<String, Vec<Rc<str>>>,
    names: Vec<Rc<str>>,
    has_snapshot: Cell<bool>,
    shapes: Rc<RefCell<Shapes>>,
    players: Rc<Players>,
    events: Rc<Events>,
    references: Rc<References>,
    convar_listeners: Rc<Listeners>,
}

struct ScriptResource {
    definition: Rc<ResourceDefinition>,
    status: ResourceStatus,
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
            own.slot.raw_set(1, &own.names[state as usize])?;
        }
        self.state.set(state);
        Ok(())
    }
}

impl ScriptResources {
    fn new(catalog: &ResourceCatalog, sessions: Option<Sessions>) -> Self {
        let names: Vec<Rc<str>> = catalog.registry_names().map(Rc::from).collect();
        let mut providers: HashMap<String, Vec<Rc<str>>> = HashMap::new();
        let entries = names
            .iter()
            .map(|name| {
                let definition = Rc::clone(catalog.resource(name).expect("catalog registry entry"));
                for provided in definition.metadata.entries(b"provide") {
                    if let Ok(provided) = std::str::from_utf8(provided) {
                        providers
                            .entry(provided.to_owned())
                            .or_default()
                            .push(Rc::clone(name));
                    }
                }
                (
                    Rc::clone(name),
                    ScriptResource {
                        definition,
                        status: ResourceStatus::new(),
                    },
                )
            })
            .collect();
        Self {
            entries,
            providers,
            names,
            has_snapshot: Cell::new(false),
            shapes: Rc::default(),
            players: Rc::new(Players::new(sessions)),
            events: Rc::default(),
            references: Rc::default(),
            convar_listeners: Rc::default(),
        }
    }

    fn find(&self, name: &str) -> Option<(&str, &ScriptResource)> {
        let exact = self.entries.get_key_value(name);
        if exact.is_none_or(|(_, resource)| resource.status.state.get() == ResourceState::Stopped)
            && let Some(providers) = self.providers.get(name)
        {
            for provider in providers {
                let resource = &self.entries[provider];
                if exact.is_none() || resource.status.state.get() == ResourceState::Started {
                    return Some((provider, resource));
                }
            }
        }
        exact.map(|(name, resource)| (name.as_ref(), resource))
    }

    fn snapshot_count(&self) -> i32 {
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

#[derive(Clone, Copy, PartialEq, Eq)]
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
    #[cfg(test)]
    pub(crate) fn start(catalog: &ResourceCatalog, config: &ServerConfig) -> Result<Self> {
        Self::start_with_state(
            catalog,
            config,
            crate::config::StartupState::new(config),
            None,
        )
    }

    pub(crate) fn start_with_state(
        catalog: &ResourceCatalog,
        config: &ServerConfig,
        state: SharedStartupState,
        sessions: Option<Sessions>,
    ) -> Result<Self> {
        let requested = &config.start_resources;
        if requested.is_empty() && config.startup_commands.is_empty() {
            return Ok(Self {
                resources: Vec::new(),
            });
        }

        let script_resources = Rc::new(ScriptResources::new(catalog, sessions));
        let mut seen = HashSet::new();
        for name in requested {
            ensure!(
                seen.insert(name.as_str()),
                "start_resources contains duplicate resource {name:?}"
            );
            ensure!(
                script_resources.find(name).is_some(),
                "start_resources refers to unknown resource {name:?}"
            );
        }

        let write_permissions = Rc::new(config.resource_write_permissions.clone());
        let kvp_store = Rc::new(KvpStore::new(&config.server_root, Arc::clone(&state)));
        let mut resources = HashMap::with_capacity(requested.len());
        let startup_names = config
            .startup_commands
            .iter()
            .filter_map(|command| command.apply(&state));
        for requested_name in requested.iter().map(String::as_str).chain(startup_names) {
            let Some((name, resource)) = script_resources.find(requested_name) else {
                eprintln!("Couldn't find resource {requested_name}.");
                continue;
            };
            if resource.status.state.get() == ResourceState::Started {
                continue;
            }
            resource.status.set(ResourceState::Starting)?;
            let lua = start_resource(
                name,
                &resource.definition,
                Rc::clone(&script_resources),
                Arc::clone(&state),
                Rc::clone(&write_permissions),
                Rc::clone(&kvp_store),
            )
            .with_context(|| format!("could not start resource {name:?}"))?;
            resource.status.set(ResourceState::Started)?;
            resources.insert(
                name,
                StartedResource {
                    name: name.to_owned(),
                    _lua: lua,
                },
            );
        }

        let resources = catalog
            .registry_names()
            .filter_map(|name| resources.remove(name))
            .collect();
        Ok(Self { resources })
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.resources.iter().map(|resource| resource.name.as_str())
    }

    pub(crate) async fn run_scheduler(&self) {
        loop {
            let deadline = self
                .resources
                .iter()
                .filter_map(|resource| scheduler::next_deadline(&resource._lua))
                .min();
            let Some(deadline) = deadline else {
                return std::future::pending().await;
            };
            tokio::time::sleep_until(deadline.into()).await;
            let now = Instant::now();
            for resource in &self.resources {
                scheduler::tick(&resource._lua, &resource.name, now);
            }
            tokio::task::yield_now().await;
        }
    }
}

fn start_resource(
    name: &str,
    definition: &ResourceDefinition,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
    kvp_store: Rc<KvpStore>,
) -> Result<Lua> {
    let lua = new_vm()?;
    natives::register(
        &lua,
        name,
        Rc::clone(&resources),
        state,
        write_permissions,
        kvp_store,
    )?;
    scheduler::register(&lua)?;
    for script in definition.metadata.scripts() {
        if lua
            .app_data_ref::<InstructionBudget>()
            .is_some_and(|budget| budget.0.get() == 0)
        {
            break;
        }
        let Ok(script) = std::str::from_utf8(script) else {
            continue;
        };
        if !script.contains(".lua") && !script.contains(['*', '?']) {
            continue;
        }
        let (root, paths) = match startup_script_paths(&resources, &definition.root, script) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("resource {name:?} could not load script {script:?}: {error:#}");
                continue;
            }
        };
        if paths.is_empty() {
            eprintln!("resource {name:?} could not load script {script:?}: no files matched");
            continue;
        }
        for relative in paths {
            if !relative.to_string_lossy().contains(".lua") {
                continue;
            }
            if lua
                .app_data_ref::<InstructionBudget>()
                .is_some_and(|budget| budget.0.get() == 0)
            {
                break;
            }
            let reference = if script.starts_with('@') {
                script.to_owned()
            } else {
                format!("@{name}/{}", relative.to_string_lossy().replace('\\', "/"))
            };
            let result = resolve_file(root, &root.join(relative))
                .and_then(|file| exec_file(&lua, &file, Some(&reference)));
            if let Err(error) = result {
                eprintln!("resource {name:?} could not load script {script:?}: {error:#}");
            }
        }
    }
    Ok(lua)
}

fn startup_script_paths<'a>(
    resources: &'a ScriptResources,
    resource_root: &'a Path,
    script: &str,
) -> Result<(&'a Path, Vec<PathBuf>)> {
    let Some(reference) = script.strip_prefix('@') else {
        return Ok((
            resource_root,
            manifest::script_paths(resource_root, script)?,
        ));
    };
    let (target_name, relative) = reference
        .split_once('/')
        .filter(|(name, path)| !name.is_empty() && !path.is_empty())
        .context("expected a resource script reference in the form @resource/path")?;
    ensure!(
        !relative.contains(['*', '?']),
        "resource script references require an explicit path"
    );
    let path = manifest::script_path(relative)?;
    let (_, target) = resources
        .find(target_name)
        .with_context(|| format!("referenced resource {target_name:?} was not found"))?;
    Ok((&target.definition.root, vec![path]))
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

    lua.set_app_data(InstructionBudget(Cell::new(MAX_INSTRUCTIONS)));
    lua.set_hook(instruction_triggers(), instruction_hook)?;
    Ok(lua)
}

fn instruction_triggers() -> HookTriggers {
    HookTriggers::new().every_nth_instruction(HOOK_INTERVAL)
}

fn instruction_hook(lua: &Lua, _: &mlua::debug::Debug) -> mlua::Result<VmState> {
    let remaining = lua
        .app_data_ref::<InstructionBudget>()
        .expect("VM instruction budget");
    let budget = remaining.0.get().saturating_sub(HOOK_INTERVAL);
    remaining.0.set(budget);
    if budget == 0 {
        return Err(mlua::Error::runtime("Lua instruction budget exceeded"));
    }
    Ok(VmState::Continue)
}

fn exec_file(lua: &Lua, path: &Path, reference: Option<&str>) -> Result<()> {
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

    let chunk_name = match reference {
        Some(reference) => format!("@{reference}"),
        None => format!("@{}", path.display()),
    };
    natives::stack_trace::reset(lua);
    lua.load(source)
        .set_name(chunk_name)
        .set_mode(ChunkMode::Text)
        .exec()
        .with_context(|| format!("could not execute Lua file {}", path.display()))
}

#[cfg(test)]
mod tests {
    use mlua::debug::DebugEvent;

    use super::*;

    fn start_scripts(catalog: &ResourceCatalog, requested: &[&str]) -> Result<ScriptRuntime> {
        let mut config = ServerConfig::default();
        config
            .start_resources
            .extend(requested.iter().map(|&name| name.to_owned()));
        ScriptRuntime::start(catalog, &config)
    }

    fn verify_resource_assertions(runtime: &ScriptRuntime) -> Result<()> {
        for resource in &runtime.resources {
            ensure!(
                resource
                    ._lua
                    .globals()
                    .get::<bool>("fixture_verified")
                    .unwrap_or(false),
                "Lua checks did not finish in {:?}",
                resource.name
            );
        }
        Ok(())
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
        fs::write(
            first.join("fxmanifest.lua"),
            "fx_version 'cerulean'
game 'gta5'
manifest_only = true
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
fixture_verified = true",
        )?;
        let second = root.path().join("second");
        fs::create_dir(&second)?;
        fs::write(second.join("__resource.lua"), "server_script 'server.lua'")?;
        fs::write(
            second.join("server.lua"),
            "assert(GetCurrentResourceName() == 'second')
assert(sequence == nil)
assert(io == nil and os == nil and package == nil and debug == nil)
assert(load == nil and dofile == nil and loadfile == nil and coroutine == nil)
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
            fs::write(path, contents)?;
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
        fs::write(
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
        verify_resource_assertions(&runtime)?;
        let first = runtime
            .resources
            .iter()
            .find(|resource| resource.name == "first")
            .context("first resource did not start")?;
        first
            ._lua
            .load(
                "assert(GetResourceState('first') == 'started')\n\
             assert(GetResourceState('second') == 'started')",
            )
            .exec()?;
        for invalid in ["", "nil", "false", "0", "-0.0"] {
            let error = first
                ._lua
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
assert(GetResourceByFindIndex({__data = 2}) == two)
assert(GetResourceByFindIndex(setmetatable({}, {__data = function() return 1 end})) == one)
assert(GetResourceByFindIndex(-1) == nil)
assert(GetResourceByFindIndex(3) == nil)
assert(GetResourceByFindIndex(math.maxinteger) == nil)
fixture_verified = true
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
        fs::write(
            root.path().join("real/fxmanifest.lua"),
            "provide 'alias'
provide 'replaced'
server_script 'server.lua'",
        )?;
        fs::write(root.path().join("replaced/fxmanifest.lua"), "")?;
        fs::write(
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
        let lua = &runtime.resources[0]._lua;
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

    #[test]
    fn validates_resource_names_before_executing_any_scripts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("test");
        fs::create_dir(&directory)?;
        fs::write(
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
        let lua = new_vm()?;
        let error = lua
            .load("while true do end")
            .exec()
            .expect_err("infinite script");
        assert!(
            format!("{error:#}").contains("Lua instruction budget exceeded"),
            "{error:#}"
        );
        Ok(())
    }

    #[test]
    fn math_library_accepts_numbers_and_preserves_argument_conversion() -> Result<()> {
        let lua = new_vm()?;
        lua.load(
            r#"
            assert(math.sqrt(9, false) == 3.0 and math.type(math.sqrt(9)) == "float")
            assert(math.sqrt("0x10") == 4.0)
            assert(math.floor("-1.25") == -2 and math.ceil(-1.25) == -1)
            assert(math.floor(math.maxinteger) == math.maxinteger)
            assert(math.floor(math.huge) == math.huge)
            assert(1 / math.sqrt(-0.0) == -math.huge)
            local nan = math.sqrt(-1)
            assert(nan ~= nan)
            local sqrt, floor = math.sqrt, math.floor
            local function evaluate(value)
                return math.floor(math.sqrt(value)) + 1
            end
            assert(evaluate(16) == 5)
            math.sqrt = function(value) return value + 1.5 end
            assert(evaluate(16) == 18)
            math.floor = function(value) return value * 2 end
            assert(evaluate(16) == 36)
            math.sqrt, math.floor = sqrt, floor
        "#,
        )
        .exec()?;
        for call in ["math.sqrt()", "math.sqrt({})", "math.floor(false)"] {
            let error = lua.load(call).exec().expect_err("invalid math argument");
            assert!(error.to_string().contains("number expected"));
        }
        Ok(())
    }

    #[test]
    fn consecutive_arithmetic_preserves_count_hook_positions() -> Result<()> {
        fn run(interval: u32, trace_lines: bool) -> Result<Vec<(Option<usize>, i64)>> {
            let lua = Lua::new();
            lua.globals().set("observed", 0)?;
            let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let observed = observations.clone();
            let mut triggers = HookTriggers::new().every_nth_instruction(interval);
            if trace_lines {
                triggers = triggers.every_line();
            }
            lua.set_hook(triggers, move |lua, debug| {
                if debug.event() == DebugEvent::Count {
                    observed
                        .borrow_mut()
                        .push((debug.current_line(), lua.globals().get("observed")?));
                }
                Ok(VmState::Continue)
            })?;
            let result = lua
                .load(
                    r#"
                    local sum = -7500000000
                    for i = 1, 41 do
                        sum = (sum + i * 31) % 5000000003
                        observed = sum
                    end
                    return sum
                    "#,
                )
                .eval::<i64>()?;
            assert_eq!(result, 2_500_026_697);
            let observations = observations.borrow().clone();
            assert!(!observations.is_empty());
            Ok(observations)
        }

        for interval in 1..=16 {
            assert_eq!(
                run(interval, false)?,
                run(interval, true)?,
                "interval {interval}"
            );
        }
        Ok(())
    }

    #[test]
    fn numeric_loop_batches_preserve_count_hook_locals() -> Result<()> {
        type Frame = (Option<usize>, [Option<(bool, u64)>; 10]);

        fn run(
            source: &str,
            interval: u32,
            trace_calls: bool,
            replace_math: bool,
        ) -> Result<(i64, Vec<Frame>)> {
            let lua = Lua::new();
            let reserve_callback_error = lua.create_function(|_, ()| Ok(()))?;
            reserve_callback_error.call::<()>(())?;
            if replace_math {
                lua.load(
                    "original_sqrt = math.sqrt; replacement_sqrt = function(n) return n + 4 end",
                )
                .exec()?;
            }
            let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let observed = observations.clone();
            let mut triggers = HookTriggers::new().every_nth_instruction(interval);
            if trace_calls {
                triggers = triggers.on_calls();
            }
            lua.set_hook(triggers, move |lua, debug| {
                if debug.event() == DebugEvent::Count {
                    let values = lua.exec_raw_lua(|raw| unsafe {
                        use mlua::ffi;

                        let state = raw.state();
                        let mut frame = std::mem::MaybeUninit::uninit();
                        if ffi::lua_getstack(state, 0, frame.as_mut_ptr()) == 0 {
                            return [None; 10];
                        }
                        std::array::from_fn(|index| {
                            let name = ffi::lua_getlocal(state, frame.as_ptr(), index as i32 + 1);
                            if name.is_null() {
                                return None;
                            }
                            let name = std::ffi::CStr::from_ptr(name).to_bytes();
                            let value = if name == b"(temporary)" {
                                None
                            } else if ffi::lua_isinteger(state, -1) != 0 {
                                Some((true, ffi::lua_tointeger(state, -1) as u64))
                            } else if ffi::lua_type(state, -1) == ffi::LUA_TNUMBER {
                                Some((false, ffi::lua_tonumber(state, -1).to_bits()))
                            } else {
                                None
                            };
                            ffi::lua_pop(state, 1);
                            value
                        })
                    });
                    observed.borrow_mut().push((debug.current_line(), values));
                    if replace_math {
                        let name = match observed.borrow().len() {
                            3 => Some("replacement_sqrt"),
                            6 => Some("original_sqrt"),
                            _ => None,
                        };
                        if let Some(name) = name {
                            let math: mlua::Table = lua.globals().get("math")?;
                            math.raw_set("sqrt", lua.globals().get::<Function>(name)?)?;
                        }
                    }
                }
                Ok(VmState::Continue)
            })?;
            let result = lua.load(source).eval::<i64>()?;
            let observations = observations.borrow().clone();
            Ok((result, observations))
        }

        for source in [
            "local sum = 3\nfor i = 1, 2000 do\n sum = (sum + i * 31) % 739\nend\nreturn sum",
            "local sum = -7\nfor i = 2000, -2000, -7 do\n sum = (i * -19 + sum) % 97\nend\nreturn sum",
            "local sum = math.maxinteger\nfor i = 1, 500, 3 do\n sum = (sum + i * 7456758678679864752) % 5000000003\nend\nreturn sum",
            "local sum = 2.5\nfor i = 1, 200 do\n sum = (sum + i * 4) % 997\nend\nreturn math.floor(sum)",
            "local sum = 0\nfor i = 1.5, 200 do\n sum = (sum + i * 4) % 997\nend\nreturn math.floor(sum)",
            "local sum = 0\nfor i = -600, 600, 3 do\n sum = (sum + math.floor(math.sqrt((i % 31)^2 + (i % 59)^2) * 4) + ((i * 81) ~ (i >> 2))) % 1699\nend\nreturn sum",
            "local sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
            "math.sqrt = function(n) return n + 4 end\nlocal sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
            "local original = math\nmath = setmetatable({}, {__index = original})\nlocal sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
            "local sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt(i) * 1e40)) % 997\nend\nreturn math.type(sum) == 'float' and 1 or 0",
            "local sum = 2147483645\nfor i = 4294967095, 4294967495, 1 do\n sum = (sum + math.floor(math.sqrt((i % 31)^2 + (i % 65537)^2))) % 2147483647\nend\nreturn sum",
        ] {
            for interval in [1, 4, 5, 7, 8, 9, 15, 16, 17, 19, 20, 23, 61, 1000, 2047] {
                let (batched, batched_frames) = run(source, interval, false, false)?;
                let (scalar, scalar_frames) = run(source, interval, true, false)?;
                assert_eq!(batched, scalar, "interval {interval}, source {source}");
                assert_eq!(batched_frames.len(), scalar_frames.len());
                for (index, (batched, scalar)) in
                    batched_frames.iter().zip(scalar_frames.iter()).enumerate()
                {
                    assert_eq!(
                        batched, scalar,
                        "interval {interval}, frame {index}, source {source}"
                    );
                }
            }
        }
        let mutable_math = "local sum = 0\nfor i = 1, 1500 do\n sum = (sum + math.floor(math.sqrt(i % 39) * 2.5)) % 997\nend\nreturn sum";
        assert_eq!(
            run(mutable_math, 97, false, true)?,
            run(mutable_math, 97, true, true)?
        );
        Ok(())
    }

    #[test]
    fn numeric_math_calls_expose_call_and_return_hooks() -> Result<()> {
        let lua = Lua::new();
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        lua.set_hook(HookTriggers::ON_CALLS.on_returns(), move |_, debug| {
            if let Some(name) = debug.names().name
                && matches!(name.as_ref(), "sqrt" | "floor")
            {
                observed
                    .borrow_mut()
                    .push((name.into_owned(), debug.event()));
            }
            Ok(VmState::Continue)
        })?;
        let result = lua
            .load(
                r#"
                local sum = 0
                for i = 1, 4 do
                    sum = sum + math.floor(math.sqrt(i))
                end
                return sum
                "#,
            )
            .eval::<i64>()?;
        assert_eq!(result, 5);
        let expected = ["sqrt", "floor"]
            .repeat(4)
            .into_iter()
            .flat_map(|name| {
                [DebugEvent::Call, DebugEvent::Ret].map(|event| (name.to_owned(), event))
            })
            .collect::<Vec<_>>();
        assert_eq!(*events.borrow(), expected);
        Ok(())
    }

    #[test]
    fn counts_instructions_across_chunks_and_metamethod_calls() -> Result<()> {
        let lua = new_vm()?;
        lua.set_app_data(InstructionBudget(Cell::new(HOOK_INTERVAL)));
        lua.load("local total = 0; for _ = 1, 100 do total = total + 1 end; first = total")
            .exec()?;
        let error = lua
            .load(
                r#"
                    local arg = setmetatable({}, { __add = function(_, value)
                        executed = value
                        return 0
                    end })
                    for i = 1, 1000 do
                        local result = arg + i
                    end
                "#,
            )
            .exec()
            .expect_err("instruction budget must carry across Lua chunks");
        assert!(
            format!("{error:#}").contains("Lua instruction budget exceeded"),
            "{error:#}"
        );
        assert_eq!(lua.globals().get::<i64>("first")?, 100);
        assert_eq!(lua.globals().get::<i64>("executed")?, 130);
        Ok(())
    }

    #[test]
    fn continues_with_later_scripts_after_a_lua_failure() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("broken");
        fs::create_dir(&directory)?;
        fs::write(
            directory.join("fxmanifest.lua"),
            "server_scripts {'first.lua', 'second.lua'}",
        )?;
        fs::write(directory.join("first.lua"), "error('first script failed')")?;
        fs::write(directory.join("second.lua"), "second_ran = true")?;
        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = start_scripts(&catalog, &["broken"])?;
        assert!(
            runtime.resources[0]
                ._lua
                .globals()
                .get::<bool>("second_ran")?
        );
        Ok(())
    }
}
