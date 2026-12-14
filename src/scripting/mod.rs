mod administration;
mod json;
mod lifecycle;
mod managed;
pub(crate) mod manifest;
mod messagepack;
mod msgpack;
mod natives;
mod node;
mod runtime_helpers;
mod scheduler;
mod traceback;
mod trusted_builds;
pub(crate) mod txadmin;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, LuaString, StdLib, Table, Value, VmState,
    chunk::ChunkMode,
};

use crate::{
    config::SharedStartupState,
    resources::{RegistryOrder, ResourceCatalog, ResourceDefinition},
    server::{CustomResources, Sessions},
};

use self::natives::{
    colshapes::Shapes, convar_listeners::Listeners, events::Events, kvp::KvpStore,
    players::Players, references::References,
};

pub(crate) const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
const MAX_LUA_MEMORY: usize = 16 * 1024 * 1024;
const MAX_INSTRUCTIONS: u32 = 1_000_000;
const HOOK_INTERVAL: u32 = 1_000;
const SOURCE_BYTES_PER_INSTRUCTION: u32 = 16;

struct InstructionBudget(Cell<u32>);

pub(crate) use administration::CommandRequest;
pub(crate) use lifecycle::ScriptRuntime;

struct StartedResource {
    protected: RefCell<Option<crate::escrow::Asset>>,
    managed: RefCell<Option<managed::Host>>,
    active: Cell<bool>,
    name: String,
    lua: Option<Lua>,
    node: RefCell<Option<node::Host>>,
    status: Rc<ResourceStatus>,
}

#[cfg(test)]
impl StartedResource {
    fn test_lua(&self) -> &Lua {
        self.lua.as_ref().expect("expected a Lua resource")
    }
}

struct ScriptResources {
    open_writers: RefCell<HashSet<PathBuf>>,
    write_permissions: RefCell<BTreeMap<String, Vec<String>>>,
    json_decode_bytes: BTreeMap<String, usize>,
    lifecycle: RefCell<Weak<lifecycle::ResourceLifecycle>>,
    registry: RefCell<ResourceRegistry>,
    client_packages: RefCell<CustomResources>,
    snapshot: RefCell<Vec<Rc<str>>>,
    snapshot_current: Cell<bool>,
    shapes: Rc<RefCell<Shapes>>,
    players: Rc<Players>,
    events: Rc<Events>,
    server_events: Option<tokio::sync::mpsc::Sender<crate::server::ServerEvent>>,
    world: Option<crate::server::ScriptWorld>,
    state_bags: Rc<natives::state_bags::StateBags>,
    references: Rc<References>,
    convar_listeners: Rc<Listeners>,
    http: Rc<natives::http::Handlers>,
    outbound_http: Rc<natives::outbound_http::Requests>,
    resource_scans: Rc<natives::resource_scan::ResourceScans>,
    outbound_reply: tokio::sync::mpsc::UnboundedSender<natives::outbound_http::Completed>,
    admin: Rc<administration::Administration>,
    txadmin: Option<txadmin::Intercom>,
}

struct ResourceRegistry {
    entries: HashMap<Rc<str>, Rc<ScriptResource>>,
    providers: HashMap<String, Vec<Rc<str>>>,
    retired_providers: HashMap<String, Rc<ResourceDefinition>>,
    discovery_names: Vec<Rc<str>>,
    order: RegistryOrder,
}

struct ScriptResource {
    definition: Rc<ResourceDefinition>,
    status: Rc<ResourceStatus>,
}

struct ResourceStatus {
    state: Cell<ResourceState>,
    tick_requested: Cell<bool>,
    own_lua_state: RefCell<Option<OwnLuaState>>,
}

struct OwnLuaState {
    slot: Table,
    names: [LuaString; 3],
}

impl ResourceStatus {
    fn new() -> Self {
        Self {
            state: Cell::new(ResourceState::Stopped),
            tick_requested: Cell::new(false),
            own_lua_state: RefCell::new(None),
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
        let mut own_state = self.own_lua_state.borrow_mut();
        if own_state.is_some() {
            return Err(mlua::Error::runtime(
                "resource already has a Lua state slot",
            ));
        }
        *own_state = Some(OwnLuaState {
            slot: slot.clone(),
            names,
        });
        Ok(slot)
    }

    fn set(&self, state: ResourceState) -> mlua::Result<()> {
        if let Some(own) = self.own_lua_state.borrow().as_ref() {
            own.slot.raw_set(1, &own.names[state as usize])?;
        }
        self.state.set(state);
        if state == ResourceState::Stopped {
            self.tick_requested.set(false);
        }
        Ok(())
    }
}

impl ResourceRegistry {
    fn new(catalog: &ResourceCatalog) -> Self {
        let discovery_names: Vec<_> = catalog.discovery_names().map(Rc::<str>::from).collect();
        let entries = discovery_names
            .iter()
            .map(|name| {
                let definition =
                    Rc::clone(catalog.resource(name).expect("catalog discovery entry"));
                let resource = ScriptResource {
                    definition,
                    status: Rc::new(ResourceStatus::new()),
                };
                (Rc::clone(name), Rc::new(resource))
            })
            .collect();
        let mut registry = Self {
            entries,
            providers: HashMap::new(),
            retired_providers: HashMap::new(),
            discovery_names,
            order: catalog.registry_order.clone(),
        };
        registry.refresh_providers();
        registry
    }

    fn refresh(&mut self, catalog: &ResourceCatalog) {
        for name in catalog.discovery_names() {
            let definition = Rc::clone(catalog.resource(name).expect("catalog discovery entry"));
            let previous = self.entries.get(name);
            let name: Rc<str> = Rc::from(name);
            let status = match previous {
                Some(resource) if resource.definition.root == definition.root => {
                    Rc::clone(&resource.status)
                }
                _ => {
                    if let Some(previous) = previous {
                        for alias in previous.definition.metadata.entries(b"provide") {
                            if let Ok(alias) = std::str::from_utf8(alias)
                                && self.providers.get(alias).and_then(|names| names.first())
                                    == Some(&name)
                            {
                                self.retired_providers
                                    .entry(alias.into())
                                    .or_insert_with(|| Rc::clone(&previous.definition));
                            }
                        }
                    }
                    self.order.remove(&name);
                    self.order.insert(name.to_string());
                    self.discovery_names.retain(|entry| entry != &name);
                    self.discovery_names.push(Rc::clone(&name));
                    Rc::new(ResourceStatus::new())
                }
            };
            self.entries
                .insert(name, Rc::new(ScriptResource { definition, status }));
        }
        self.refresh_providers();
    }

    fn refresh_providers(&mut self) {
        self.providers.clear();
        for name in &self.discovery_names {
            let resource = &self.entries[name];
            for provided in resource.definition.metadata.entries(b"provide") {
                if let Ok(provided) = std::str::from_utf8(provided) {
                    self.providers
                        .entry(provided.to_owned())
                        .or_default()
                        .push(Rc::clone(name));
                }
            }
        }
    }

    fn find(&self, name: &str) -> Option<(Rc<str>, Rc<ScriptResource>)> {
        let exact = self.entries.get_key_value(name);
        if exact.is_none() && self.retired_providers.contains_key(name) {
            return None;
        }
        if exact.is_none_or(|(_, resource)| resource.status.state.get() == ResourceState::Stopped)
            && let Some(providers) = self.providers.get(name)
        {
            for provider in providers {
                let resource = &self.entries[provider];
                if exact.is_none() || resource.status.state.get() == ResourceState::Started {
                    return Some((Rc::clone(provider), Rc::clone(resource)));
                }
            }
        }
        exact.map(|(name, resource)| (Rc::clone(name), Rc::clone(resource)))
    }
}

impl ScriptResources {
    fn new(
        catalog: &ResourceCatalog,
        config: &crate::config::ServerConfig,
        sessions: Option<Sessions>,
        state: SharedStartupState,
        server_events: Option<tokio::sync::mpsc::Sender<crate::server::ServerEvent>>,
        world: Option<crate::server::ScriptWorld>,
        outbound_reply: tokio::sync::mpsc::UnboundedSender<natives::outbound_http::Completed>,
    ) -> Self {
        let references = Rc::new(References::default());
        let convar_listeners = Rc::new(Listeners::default());
        let state_bags = Rc::new(natives::state_bags::StateBags::new(
            world.clone().unwrap_or_default(),
            Rc::clone(&references),
        ));
        let admin = Rc::new(administration::Administration::new(
            state,
            sessions.clone(),
            world.clone(),
            Rc::clone(&references),
            Rc::clone(&convar_listeners),
        ));
        Self {
            open_writers: RefCell::default(),
            write_permissions: RefCell::new(config.resource_write_permissions.clone()),
            json_decode_bytes: config.json_decode_bytes.clone(),
            lifecycle: RefCell::default(),
            registry: RefCell::new(ResourceRegistry::new(catalog)),
            client_packages: RefCell::new(CustomResources::new(
                &config.server_root,
                config.local_builtin_resources,
            )),
            snapshot: RefCell::default(),
            snapshot_current: Cell::new(false),
            shapes: Rc::default(),
            players: Rc::new(Players::new(sessions)),
            events: Rc::default(),
            server_events,
            world,
            state_bags,
            references,
            convar_listeners,
            http: Rc::new(natives::http::Handlers::default()),
            outbound_http: Rc::default(),
            resource_scans: Rc::new(natives::resource_scan::ResourceScans::new(
                config.server_root.clone(),
                config.resources_dir.clone(),
            )),
            outbound_reply,
            txadmin: config.txadmin.clone(),
            admin,
        }
    }

    fn set_file_permission(&self, caller: &str, operation: &str, target: &str) {
        let mut grants = self.write_permissions.borrow_mut();
        match operation {
            "write" => {
                let targets = grants.entry(caller.into()).or_default();
                if !targets.iter().any(|name| name == target) {
                    targets.push(target.into());
                }
            }
            "read" => {
                if let Some(targets) = grants.get_mut(caller) {
                    targets.retain(|name| name != target);
                }
            }
            _ => {}
        }
    }

    fn write_granted(&self, caller: &str, target: &str) -> bool {
        target == caller
            || self
                .write_permissions
                .borrow()
                .get(caller)
                .is_some_and(|targets| targets.iter().any(|name| name == target))
    }

    fn find(&self, name: &str) -> Option<(Rc<str>, Rc<ScriptResource>)> {
        self.registry.borrow().find(name)
    }

    fn exact(&self, name: &str) -> Option<Rc<ScriptResource>> {
        self.registry.borrow().entries.get(name).cloned()
    }

    fn name_for_script_hash(&self, script_hash: u32) -> Option<Rc<str>> {
        let registry = self.registry.borrow();
        registry.order.names().find_map(|name| {
            let hash =
                crate::hash::rage_hash(name.bytes().take(63).map(|byte| byte.to_ascii_lowercase()));
            if hash != script_hash {
                return None;
            }
            registry
                .entries
                .get_key_value(name)
                .map(|(name, _)| Rc::clone(name))
        })
    }

    fn snapshot_count(&self) -> i32 {
        if self.snapshot_current.get() {
            return self.snapshot.borrow().len() as i32;
        }
        let registry = self.registry.borrow();
        let mut snapshot = self.snapshot.borrow_mut();
        snapshot.clear();
        snapshot.extend(registry.order.names().map(|name| {
            Rc::clone(
                registry
                    .entries
                    .get_key_value(name)
                    .expect("registry entry")
                    .0,
            )
        }));
        self.snapshot_current.set(true);
        snapshot.len() as i32
    }

    fn snapshot_name(&self, index: usize) -> Option<Rc<str>> {
        self.snapshot.borrow().get(index).cloned()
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

fn start_resource(
    name: &str,
    definition: &ResourceDefinition,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    kvp_store: Rc<KvpStore>,
    node: Option<&mut node::Host>,
    native_lua: bool,
) -> Result<Lua> {
    let lua = new_vm()?;
    lua.set_app_data(state.clone());
    let _watch = crate::watchdog::resource(name, || "start".into());
    let _span = crate::profiler::resource(&state, name, "start");
    natives::register(&lua, name, Rc::clone(&resources), state.clone(), kvp_store)?;
    scheduler::register(&lua)?;
    runtime_helpers::register(&lua)?;
    if let Some(&limit) = resources.json_decode_bytes.get(name) {
        lua.set_app_data(json::DecodeLimit(limit));
    }
    json::register(&lua)?;
    msgpack::register(&lua)?;
    if name == "monitor"
        && let Some(connection) = &resources.txadmin
    {
        connection.bind(&lua, &resources)?;
        if definition.system {
            connection.bind_menu(&lua, &resources.players)?;
        }
    }
    if let Some(host) = node {
        host.bind(&lua, &resources.state_bags.world)?;
    }
    if native_lua {
        return Ok(lua);
    }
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
                crate::console::line(
                    &format!("script:{name}"),
                    format_args!("resource {name:?} could not load script {script:?}: {error:#}"),
                    true,
                );
                continue;
            }
        };
        if paths.is_empty() {
            crate::console::line(
                &format!("script:{name}"),
                format_args!(
                    "resource {name:?} could not load script {script:?}: no files matched"
                ),
                true,
            );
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
            let result = resolve_file(&root, &root.join(relative))
                .and_then(|file| exec_file(&lua, &file, Some(&reference)));
            if let Err(error) = result {
                crate::console::line(
                    &format!("script:{name}"),
                    format_args!("resource {name:?} could not load script {script:?}: {error:#}"),
                    true,
                );
            }
        }
    }
    Ok(lua)
}

fn protected_resource(resource: &ResourceDefinition) -> Result<bool> {
    match std::fs::symlink_metadata(resource.root.join(".fxap")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("could not check Asset Escrow metadata"),
        Ok(_) => Ok(true),
    }
}

fn startup_script_paths(
    resources: &ScriptResources,
    resource_root: &Path,
    script: &str,
) -> Result<(PathBuf, Vec<PathBuf>)> {
    let Some(reference) = script.strip_prefix('@') else {
        return Ok((
            resource_root.to_path_buf(),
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
    ensure!(
        !protected_resource(&target.definition)?,
        "cannot import a script from {target_name}: Asset Escrow (.fxap) requires Cfx entitlement verification."
    );
    Ok((target.definition.root.clone(), vec![path]))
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
    for key in ["dofile", "loadfile"] {
        globals.raw_set(key, Value::Nil)?;
    }
    let charge_source = lua.create_function(|lua, bytes: u32| {
        charge_instruction_budget(lua, bytes.div_ceil(SOURCE_BYTES_PER_INSTRUCTION).max(1))
    })?;
    let check_budget = lua.create_function(|lua, ()| charge_instruction_budget(lua, 0))?;
    let error_value = lua.create_function(|lua, value: Value| {
        if let Value::Error(error) = &value {
            let mut cause = error.as_ref();
            while let mlua::Error::CallbackError { cause: inner, .. } = cause {
                cause = inner;
            }
            if let mlua::Error::RuntimeError(message) = cause {
                return Ok(Value::String(lua.create_string(message)?));
            }
        }
        Ok(value)
    })?;
    let wrappers = lua.create_table()?;
    lua.set_named_registry_value("resource.traceback.wrappers", &wrappers)?;
    lua.set_named_registry_value("resource.traceback.main", lua.current_thread())?;
    lua.load(include_str!("resource_base.lua"))
        .set_name("Resource base library")
        .call::<()>((
            charge_source,
            check_budget,
            MAX_SOURCE_BYTES,
            lua.create_function(traceback::format)?,
            error_value,
            wrappers,
        ))?;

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
    charge_instruction_budget(lua, HOOK_INTERVAL)?;
    Ok(VmState::Continue)
}

fn charge_instruction_budget(lua: &Lua, instructions: u32) -> mlua::Result<()> {
    let remaining = lua
        .app_data_ref::<InstructionBudget>()
        .expect("VM instruction budget");
    let budget = remaining.0.get().saturating_sub(instructions);
    remaining.0.set(budget);
    if budget == 0 {
        return Err(mlua::Error::runtime("Lua instruction budget exceeded"));
    }
    Ok(())
}

fn exec_file(lua: &Lua, path: &Path, reference: Option<&str>) -> Result<()> {
    let source = read_source(path, "Lua", MAX_SOURCE_BYTES)?;

    let chunk_name = match reference {
        Some(reference) => format!("@{reference}"),
        None => format!("@{}", path.display()),
    };
    natives::stack_trace::reset(lua);
    let chunk = lua
        .load(source)
        .set_name(chunk_name)
        .set_mode(ChunkMode::Text);
    if reference.is_some() {
        chunk
            .into_function()
            .and_then(|function| scheduler::run_immediate(lua, function))
    } else {
        chunk.exec()
    }
    .with_context(|| format!("could not execute Lua file {}", path.display()))
}

fn read_source(path: &Path, language: &str, limit: u64) -> Result<Vec<u8>> {
    let metadata = fs::metadata(path)
        .with_context(|| format!("could not inspect {language} file {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "{language} source {} is not a regular file",
        path.display()
    );
    let file = File::open(path)
        .with_context(|| format!("could not open {language} file {}", path.display()))?;
    let mut source = Vec::with_capacity(metadata.len().min(limit) as usize);
    file.take(limit + 1)
        .read_to_end(&mut source)
        .with_context(|| format!("could not read {language} file {}", path.display()))?;
    ensure!(
        source.len() as u64 <= limit,
        "{language} source {} exceeds {limit} bytes",
        path.display()
    );

    Ok(source)
}

#[cfg(test)]
mod tests {
    use mlua::debug::DebugEvent;

    use super::*;
    use crate::config::{ServerConfig, StartupState};

    fn write_manifest(path: PathBuf, declarations: &str) -> std::io::Result<()> {
        fs::write(
            path,
            format!("fx_version 'cerulean'\ngame 'gta5'\n{declarations}"),
        )
    }

    fn start_scripts(catalog: &ResourceCatalog, requested: &[&str]) -> Result<ScriptRuntime> {
        let mut config = ServerConfig::default();
        config
            .start_resources
            .extend(requested.iter().map(|&name| name.to_owned()));
        ScriptRuntime::start(catalog, &config)
    }

    fn verify_resource_assertions(runtime: &ScriptRuntime) -> Result<()> {
        for resource in runtime.lifecycle.resources.borrow().iter() {
            ensure!(
                resource
                    .test_lua()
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
    fn get_all_objects_lists_live_objects_in_creation_order() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("object_pool");
        fs::create_dir(&directory)?;
        fs::write(
            directory.join("fxmanifest.lua"),
            include_str!("../../tests/fixtures/onesync-object-pool/fxmanifest.lua"),
        )?;
        fs::write(
            directory.join("server.lua"),
            include_str!("../../tests/fixtures/onesync-object-pool/server.lua"),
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
    fn runtime_helpers_support_framework_startup_and_promise_waiters() -> Result<()> {
        let root = tempfile::tempdir()?;
        let resource = root.path().join("helper");
        fs::create_dir(&resource)?;
        write_manifest(
            resource.join("fxmanifest.lua"),
            "server_script 'server.lua'",
        )?;
        fs::create_dir_all(resource.join("locales"))?;
        fs::write(resource.join("locales/en.json"), "{}")?;
        fs::write(
            resource.join("server.lua"),
            r#"
assert(os.getenv('PATH') == nil and os.execute == nil and os.remove == nil and not io.open("C:/Windows/win.ini"))
assert(type(os.time()) == 'number' and type(os.date('%Y')) == 'string')
local root = GetResourcePath('helper'):gsub('//', '/'):gsub('\\', '/')
local dir = assert(io.popen('ls "'..root..'/locales/"'))
local listing = assert(io.readdir(GetResourcePath('helper')..'/locales'))
assert(listing:lines()() == 'en.json' and listing:close())
assert(not io.readdir(root..'/../') and not io.readdir('C:/Windows'))
local nextFile = dir:lines()
assert(nextFile() == 'en.json' and nextFile() == nil and dir:close())
assert(not io.popen('ls "'..root..'/../"') and not io.popen('echo test'))
assert(not io.popen('ls "'..root..'/locales/"', 'w'))
local mt = {}
local t = setmetatable({a=1,{},false}, mt)
local n = table.clone(t)
assert(n[1] == t[1] and n.a == 1 and not getmetatable(n))
assert(table.type(n) == 'mixed' and table.type({1}) == 'array' and table.type({k=true}) == 'hash')
assert(table.wipe(t) == t and getmetatable(t) == mt and table.type(t) == 'empty')
assert(table.type(table.create(0, 3)) == 'empty' and not pcall(table.create, -1, 0))
assert(string.strjoin('-', string.strsplit('ab','cabcbd')) == 'c--c-d')
assert(string.strjoin('|', string.strsplit(',', '1,2,3', 2)) == '1|2,3')
assert(select('#', string.strsplit('.', 'a..bc.d.')) == 5)
assert(pcall(TriggerClientEvent, 'test', -1, {callback = function() end}))
assert(joaat('ADDER') == -1216765807 and joaat('abc') == -317513893)
assert(joaat('a'..string.char(0)..'b') == 1528948502)
assert(joaat(string.char(195,169)) == 26298542)
assert(joaat(true) == 1 and joaat(false) == 0 and joaat(1.9) == 0)
assert(joaat(4294967295) == 4294967295 and not pcall(joaat, {}))
local function inspect()
    local frame = debug.getinfo(1, 'Sl')
    assert(frame.short_src == '@helper/server.lua' and frame.source == '@@helper/server.lua', frame.source)
    assert(frame.what == 'Lua' and frame.currentline > 0 and frame.func == nil)
    assert(debug.getinfo(999, 'S') == nil and debug.getlocal == nil and debug.getregistry == nil)
end
inspect()
local p, first, second = promise.new()
assert(p.state == 0)
assert(Citizen.CreateThreadNow(function() first = Citizen.Await(p) end))
assert(Citizen.CreateThreadNow(function() second = Citizen.Await(p) end))
assert(first == nil and second == nil)
local child = p:next(function(v) return v + 1 end)
assert(p:resolve(42) == p and p.state == 3 and p.value == 42)
assert(first == 42 and second == 42 and Citizen.Await(child) == 43)
assert(p:reject('late').value == 42)
local rejected = promise.new():reject('failure')
assert(rejected.state == 4 and not pcall(Citizen.Await, rejected))
assert(rejected:next(nil, function(e) return e end).value == 'failure')
assert(not Citizen.CreateThreadNow(function() first = 0 end) and first == 0)
fixture_verified = true
"#,
        )?;
        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = start_scripts(&catalog, &["helper"])?;
        verify_resource_assertions(&runtime)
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
assert(not pcall(function() return exports.second:removed() end))
fixture_verified = true",
        )?;
        let second = root.path().join("second");
        fs::create_dir(&second)?;
        fs::write(second.join("__resource.lua"), "server_script 'server.lua'")?;
        fs::write(
            second.join("server.lua"),
            "assert(GetCurrentResourceName() == 'second')
assert(sequence == nil)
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
    fn compares_resource_text_loading_with_stock_records() -> Result<()> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let catalog = ResourceCatalog::discover(&fixtures)?;
        let runtime = start_scripts(&catalog, &["cfxlua_host_probe"])?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources[0].test_lua();
        let records = lua
            .globals()
            .raw_get::<Table>("CfxLuaHostProbeRecords")?
            .sequence_values::<String>()
            .collect::<mlua::Result<Vec<_>>>()?;
        let stock = include_str!("../../tests/fixtures/cfxlua_host_probe/stock.records")
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(records, stock);

        lua.load(
            r#"
assert(assert(load("return 5"))() == 5)
assert(assert(load("return 5", nil, "bt"))() == 5)
assert(assert(load("return marker", nil, "t", {marker = 9}))() == 9)
assert(assert(load("return _ENV", nil, "t", nil))() == nil)
local chunk, message = load("return )", "=bad source", "t")
assert(chunk == nil and message:find("bad source:1:", 1, true))
chunk, message = load(string.char(27) .. "Lua", nil, "bt")
assert(chunk == nil and message:find("binary chunk", 1, true))
chunk, message = load("return true", nil, "b")
assert(chunk == nil and message:find("text chunk", 1, true))
chunk, message = load("return true", nil, "b\0t")
assert(chunk == nil and message:find("text chunk", 1, true))
local source = "--" .. string.rep("x", 1024 * 1024 - 2)
assert(load(source))
chunk, message = load(source .. "x")
assert(chunk == nil and message == "Lua source exceeds the byte limit")
local pieces = {"return ", "marker + ", 2, ""}
local chunk = assert(load(function() return table.remove(pieces, 1) end, "=chunks", "t", {marker=40}))
assert(chunk() == 42 and #pieces == 0)
local first = true
chunk, message = load(function()
    if first then first = false return source end
    return "x"
end)
assert(chunk == nil and message == "Lua source exceeds the byte limit")
chunk, message = load(function() error("reader stopped", 0) end)
assert(chunk == nil and message == "reader stopped")
chunk, message = load(function() return string.char(27) .. "Lua" end)
assert(chunk == nil and message:find("binary chunk", 1, true))
local result = table.pack(pcall(function(...) return ... end, nil, 7, nil))
assert(result.n == 4 and result[1] and result[2] == nil and result[3] == 7 and result[4] == nil)
local marker = {}
local ok, err = pcall(error, marker, 0)
assert(not ok and err == marker and debug.traceback(marker) == marker)
assert(debug.sethook == nil and debug.getupvalue == nil and debug.getlocal == nil)
assert(debug.traceback("hello", 1):find("hello\nstack traceback:", 1, true))
"#,
        )
        .exec()?;
        let compiled_loop = lua
            .load("assert(load('while true do end'))()")
            .exec()
            .unwrap_err();
        assert!(
            compiled_loop
                .to_string()
                .contains("Lua instruction budget exceeded")
        );

        scheduler::reset_budget(lua);
        let repeated_compiles = lua
            .load("local source = '--' .. string.rep('x', 1024 * 1024 - 2); while true do assert(load(source)) end")
            .exec()
            .unwrap_err();
        assert!(
            repeated_compiles
                .to_string()
                .contains("Lua instruction budget exceeded")
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_resource_msgpack_writes_without_losing_the_vm() -> Result<()> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let catalog = ResourceCatalog::discover(&fixtures)?;
        let runtime = start_scripts(&catalog, &["msgpack_pack_probe"])?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources[0].test_lua();
        assert!(
            lua.load("return msgpack.pack()")
                .exec()
                .unwrap_err()
                .to_string()
                .contains("MessagePack pack needs input")
        );
        assert!(
            lua.load("return msgpack.pack(string.rep('x', 1024 * 1024))")
                .exec()
                .is_err()
        );
        assert_eq!(
            lua.load("return string.byte(msgpack.pack(true))")
                .eval::<i64>()?,
            0xc3
        );
        Ok(())
    }

    #[test]
    fn catalog_decode_limit_is_local_to_the_configured_resource() -> Result<()> {
        let root = tempfile::tempdir()?;
        for name in ["catalog", "default"] {
            let resource = root.path().join(name);
            fs::create_dir(&resource)?;
            write_manifest(resource.join("fxmanifest.lua"), "server_script 'test.lua'")?;
            fs::write(
                resource.join("test.lua"),
                r#"
local ok, result = pcall(json.decode, '[]' .. string.rep(' ', 1145657))
assert(ok == (GetCurrentResourceName() == 'catalog'))
assert(not ok or type(result) == 'table')
assert(not pcall(json.decode, string.rep(' ', 1200001)))
fixture_verified = true
"#,
            )?;
        }
        let catalog = ResourceCatalog::discover(root.path())?;
        let mut config = ServerConfig::default();
        config
            .start_resources
            .extend(["catalog".into(), "default".into()]);
        config.json_decode_bytes.insert("catalog".into(), 1200000);
        verify_resource_assertions(&ScriptRuntime::start(&catalog, &config)?)
    }

    #[test]
    fn compares_resource_json_with_stock_records() -> Result<()> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let catalog = ResourceCatalog::discover(&fixtures)?;
        let runtime = start_scripts(&catalog, &["cfxlua_json_probe"])?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources[0].test_lua();
        let records = lua
            .globals()
            .raw_get::<Table>("JsonProbeRecords")?
            .sequence_values::<String>()
            .collect::<mlua::Result<Vec<_>>>()?;
        let expected = include_str!("../../tests/fixtures/cfxlua_json_probe/stock.records")
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(records, expected);
        for (script, message) in [
            (
                "json.encode(1, {keyorder = {false}})",
                "type 'boolean' is not supported as a keyorder by JSON",
            ),
            (
                "json.encode(setmetatable({x = 1}, {__jsonorder = false}))",
                "Invalid __jsonorder result",
            ),
            (
                "json.decode(string.rep('[', 64) .. 'NaN' .. string.rep(']', 64))",
                "maximum table nesting depth exceeded",
            ),
            (
                "json.decode('[NaN]' .. string.rep(' ', 1024 * 1024))",
                "JSON input exceeds the byte limit",
            ),
        ] {
            let error = lua.load(script).exec().unwrap_err();
            assert!(error.to_string().contains(message));
        }
        let error = lua
            .load("json.decode('{}', 1, nil, {__gc = function() end})")
            .exec()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Lua table finalizers are disabled")
        );
        let error = lua
            .load("json.encode({string.rep('x', 1024 * 1024)})")
            .exec()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("JSON output exceeds the byte limit")
        );
        lua.load(
            "local t = json.decode('[0,NaN,0]'); assert(t[1] == 0 and t[2] ~= t[2] and t[3] == 0)",
        )
        .exec()?;
        lua.load(
            r#"
local a, b = string.char(255), string.char(254)
local t = json.decode(('{"%s":1,"%s":2," ":3,"%s":4}'):format(a, b, a))
assert(t[a] == 4 and t[b] == 2 and t[' '] == 3)
"#,
        )
        .exec()?;
        Ok(())
    }

    #[test]
    fn keeps_resource_json_options_local_to_the_vm() -> Result<()> {
        let configured = new_vm()?;
        let independent = new_vm()?;
        json::register(&configured)?;
        json::register(&independent)?;
        configured
            .load(
                "json.setoption('pretty', true); json.setoption('null', false); json.setoption('empty_table_as_array', false)",
            )
            .exec()?;
        for option in ["pretty", "empty_table_as_array"] {
            let error = configured
                .load(format!("json.setoption('{option}', 0)"))
                .exec()
                .unwrap_err();
            assert!(error.to_string().contains("boolean expected, got number"));
        }
        configured
            .load("assert(json.getoption('pretty') and not json.getoption('null'))")
            .exec()?;
        independent
            .load("assert(not json.getoption('pretty') and json.getoption('null'))")
            .exec()?;
        configured
            .load("assert(not json.getoption('empty_table_as_array') and json.encode({}) == '{}')")
            .exec()?;
        independent
            .load("assert(json.getoption('empty_table_as_array') and json.encode({}) == '[]')")
            .exec()?;
        configured
            .load(
                r#"
json.setoption('with_hole', false)
assert(not json.getoption('with_hole') and json.encode({[2] = 2}, {pretty = false}) == '{"2":2}')
"#,
            )
            .exec()?;
        independent
            .load("assert(json.getoption('with_hole') and json.encode({[2] = 2}) == '[null,2]')")
            .exec()?;
        configured
            .load("json.setoption('decoder_preset', 'extended'); assert(json.decode('/* note */ 5') == 5)")
            .exec()?;
        independent
            .load("assert(json.getoption('decoder_preset') == 'default' and json.decode('/* note */ 5') == nil)")
            .exec()?;
        for (script, message) in [
            (
                "json.decode('/* note */' .. string.rep('[', 64) .. '1.2' .. string.rep(']', 64))",
                "maximum table nesting depth exceeded",
            ),
            (
                "json.decode('/*' .. string.rep(' ', 1024 * 1024) .. '*/ 5')",
                "JSON input exceeds the byte limit",
            ),
        ] {
            let error = configured.load(script).exec().unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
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
            .find(|resource| resource.name == "first")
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
    fn protected_calls_cannot_resume_after_budget_exhaustion() -> Result<()> {
        for source in [
            "while true do pcall(function() while true do end end) end",
            "pcall(pcall, function() while true do end end)",
            "xpcall(function() while true do end end, function() handled = true end)",
            "xpcall(error, function() while true do end end, 'failure')",
            "load(function() while true do end end)",
            "pcall(function() while true do load(string.rep(' ', 65536)) end end)",
        ] {
            let lua = new_vm()?;
            let error = lua.load(source).exec().unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("Lua instruction budget exceeded"),
                "{source}: {error}"
            );
            assert!(lua.globals().raw_get::<Value>("handled")?.is_nil());
            scheduler::reset_budget(&lua);
            assert!(lua.load("return pcall(function() end)").eval::<bool>()?);
        }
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
    fn cfxlua_syntax_in_server_files_and_loaded_chunks() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("syntax");
        fs::create_dir(&directory)?;
        write_manifest(directory.join("fxmanifest.lua"), "server_script 'test.lua'")?;
        fs::write(
            directory.join("test.lua"),
            r#"
assert(`ADDER` == -1216765807 and `adder` == GetHashKey("adder"))
assert(`` == 0 and `a\0b` ~= `a`)
assert(type `adder` == "number" and "`a`" == [[`a`]])
local calls, t = 0, { count = 3, [1] = 4 }
local function key()
    calls += 1
    return "count"
end
local function receiver()
    calls += 1
    return t
end
receiver()[key()] *= 1 + 2
assert(t.count == 9 and calls == 2)
receiver()[1] -= 2
receiver().count /= 3
assert(t.count == 3 and t[1] == 2 and calls == 4)
local missing, disabled = nil, false
missing?[key()].value += receiver()
disabled?:method(key())
assert(missing?.field.sub == nil and disabled?.field == false and calls == 4)
assert(receiver()?[key()] == 3 and calls == 6)
assert(t?.missing?.field == nil)
assert(not pcall(function() return t?.missing.field end))
local chunk = assert(load([[
    local flags = 3
    flags <<= 2
    flags |= 1
    flags >>= 1
    flags &= 5
    flags ^= 3
    return (...)?.count, flags, `ADDER`
]], "=syntax", "t", {}))
local count, flags, hash = chunk(t)
assert(count == 3 and flags == 7 and hash == -1216765807)
assert(not load("local x <const> = 1 x += 2"))
assert(not load("return x?"))
assert(not load("return `unterminated"))
fixture_verified = true
"#,
        )?;
        let catalog = ResourceCatalog::discover(root.path())?;
        verify_resource_assertions(&start_scripts(&catalog, &["syntax"])?)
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
}
