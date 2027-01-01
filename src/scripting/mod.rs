mod administration;
mod builtin;
mod csharp;
mod grants;
mod json;
mod library;
mod lifecycle;
pub(crate) mod manifest;
mod messagepack;
mod msgpack;
mod native_functions;
mod natives;
mod node;
mod performance;
mod remote;
mod runtime_helpers;
mod scheduler;
mod script_host;
mod shared_scripts;
mod stock_functions;
mod system_files;
mod tick_queue;
mod traceback;
mod trusted_builds;
pub(crate) mod txadmin;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, LuaString, StdLib, Table, Value, VmState,
    chunk::ChunkMode,
    state::{GcGenParams, GcMode},
};

use crate::{
    config::SharedStartupState,
    resources::{RegistryOrder, ResourceCatalog, ResourceDefinition},
    server::{CustomResources, Sessions},
    startup_profile::Stage,
};

use self::natives::{
    colshapes::Shapes, convar_listeners::Listeners, events::Events, kvp::KvpStore,
    players::Players, references::References,
};

pub(crate) const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
const MAX_SCRIPT_SOURCE_BYTES: u64 = 8 * MAX_SOURCE_BYTES;
const MAX_LUA_MEMORY: usize = 4 * 1024 * 1024 * 1024;
const MAX_LOAD_BYTES: u64 = 64 * MAX_SOURCE_BYTES;
const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const MAX_MANIFEST_MEMORY: usize = 16 * 1024 * 1024;
const MAX_MANIFEST_INSTRUCTIONS: u32 = 1_000_000;
const HOOK_INTERVAL: u32 = 1_000;
const SOURCE_BYTES_PER_INSTRUCTION: u32 = 16;
const WORKER_PERMISSION: &str = "add_unsafe_worker_permission";
const CSHARP_PERMISSION: &str = "add_unsafe_csharp_permission";
const CHILD_PROCESS_PERMISSION: &str = "add_unsafe_child_process_permission";

struct InstructionBudget(Cell<u32>);

pub(crate) use administration::CommandRequest;
pub(crate) use lifecycle::ScriptRuntime;
pub(crate) use node::check_ahead as check_node_ahead;
#[cfg(fxserver_bundle)]
pub(crate) use node::trust_bundled as trust_bundled_node;

struct StartedResource {
    sample: Cell<lifecycle::dashboard::Sample>,
    protected: RefCell<Option<crate::escrow::Asset>>,
    active: Cell<bool>,
    name: std::sync::Arc<str>,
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
    csharp: Rc<remote::Host>,
    protected: Rc<remote::Host>,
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
    registration: RefCell<Option<Rc<tick_queue::Registration>>>,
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
            registration: RefCell::default(),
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

    fn resolve(&self, name: &str) -> Option<(&Rc<str>, &Rc<ScriptResource>)> {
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
                    return Some((provider, resource));
                }
            }
        }
        exact
    }

    fn find(&self, name: &str) -> Option<(Rc<str>, Rc<ScriptResource>)> {
        self.resolve(name)
            .map(|(name, resource)| (Rc::clone(name), Rc::clone(resource)))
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
        let primary_port = crate::config::StartupState::read(&state).primary_tcp_port;
        let packages = CustomResources::new(&config.server_root);
        let admin = Rc::new(administration::Administration::new(
            state,
            sessions.clone(),
            world.clone(),
            Rc::clone(&convar_listeners),
            grants::Grants::new(config.resource_write_permissions.clone()),
        ));
        let events = Rc::new(Events::new(sessions.clone()));
        let printer = Rc::clone(&admin);
        let print: remote::Print = Rc::new(move |channel, text| printer.print(channel, text));
        let host = |label, launch| {
            let host = remote::Host::new(
                label,
                launch,
                Rc::clone(&print),
                Rc::clone(&events),
                Rc::clone(&references),
            );
            references.remote.add(&host);
            host
        };
        let root = config.server_root.clone();
        let csharp = host("C#", Box::new(move || csharp::launch(&root)));
        let service = config.escrow.clone();
        let protected = host(
            "protected script",
            Box::new(move || {
                let streams = service.as_ref().and_then(|service| service.take_scripts());
                let (input, output) = streams.context("the Cfx resource host has stopped")?;
                Ok(remote::Process {
                    child: None,
                    input: Box::new(input),
                    output: std::io::BufReader::new(Box::new(output)),
                    scratch: None,
                })
            }),
        );
        Self {
            csharp,
            protected,
            open_writers: RefCell::default(),
            lifecycle: RefCell::default(),
            registry: RefCell::new(ResourceRegistry::new(catalog)),
            client_packages: RefCell::new(packages),
            snapshot: RefCell::default(),
            snapshot_current: Cell::new(false),
            shapes: Rc::default(),
            events,
            players: Rc::new(Players::new(sessions)),
            server_events,
            world,
            state_bags,
            references,
            convar_listeners,
            http: Rc::new(natives::http::Handlers::default()),
            outbound_http: Rc::new(natives::outbound_http::Requests::new(primary_port)),
            resource_scans: Rc::new(natives::resource_scan::ResourceScans::new(
                config.server_root.clone(),
                config.resources_dir.clone(),
            )),
            outbound_reply,
            txadmin: config.txadmin.clone(),
            admin,
        }
    }

    fn node_permissions(&self, resource: &str) -> node::Permissions {
        self.admin.grants().node(resource)
    }

    fn node_files(&self, caller: &str) -> node::FileAccess {
        let registry = self.registry.borrow();
        let grants = self.admin.grants();
        let mut files = node::FileAccess::default();
        for name in registry.order.names().filter(|name| *name != caller) {
            if let Some(resource) = registry.entries.get(name) {
                let root = &resource.definition.root;
                let display = resource.definition.display_path.clone();
                files.read.push((root.clone(), display));
                if grants.can_write(caller, name) {
                    files.write.push(root.clone());
                }
            }
        }
        files
    }

    fn write_granted(&self, caller: &str, target: &str) -> bool {
        self.admin.grants().can_write(caller, target)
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
    scripts: &mut StartupScripts<'_>,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    kvp_store: Rc<KvpStore>,
    mut node: Option<&mut node::Host>,
    native_lua: bool,
) -> Result<Lua> {
    let definition = scripts.definition;
    let vm = Stage::Vm.start(name);
    let lua = new_vm()?;
    lua.set_app_data(state.clone());
    drop(vm);
    let _watch = crate::watchdog::resource(name, || "start".into());
    let _span = crate::profiler::resource(&state, name, "start");
    let registration = Stage::Natives.start(name);
    lua.gc_stop();
    lua.set_memory_limit(0)?;
    msgpack::register(&lua)?;
    natives::register(&lua, name, Rc::clone(&resources), state.clone(), kvp_store)?;
    scheduler::register(&lua)?;
    runtime_helpers::register(&lua)?;
    json::register(&lua)?;
    stock_functions::install(&lua)?;
    drop(registration);
    let direct_natives = !definition
        .metadata
        .entries(natives::oal::MANIFEST_KEY)
        .is_empty();
    if node.is_some() {
        natives::lazy::remember(&lua)?;
    }
    if direct_natives {
        natives::oal::install(&lua)?;
    }
    native_functions::install(&lua)?;
    natives::lazy::install(&lua, direct_natives)?;
    lua.set_memory_limit(MAX_LUA_MEMORY)?;
    lua.gc_restart();
    system_files::NATIVES_LOADER.run(&lua)?;
    system_files::run_scheduler(&lua)?;
    system_files::run_graph(&lua)?;
    let entered = script_host::enter(&lua);
    if name == "monitor"
        && let Some(connection) = &resources.txadmin
    {
        connection.bind(&lua, &resources)?;
        if definition.system {
            connection.bind_menu(&lua, &resources.players)?;
        }
    }
    if let Some(host) = &mut node {
        host.bind(&lua, &resources.state_bags.world)?;
    }
    drop(entered);
    let _scripts = Stage::Scripts.start(name);
    for script in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(script) else {
            continue;
        };
        let wildcard = script.contains(['*', '?']);
        let lua_file = script.contains(".lua") && !native_lua;
        if !lua_file && !node::javascript(script) && !wildcard {
            continue;
        }
        let (root, paths) = match scripts.paths(&resources, script) {
            Ok(source) => source,
            Err(error) => {
                resource_warning(name, script, &format!("{error:#}"));
                continue;
            }
        };
        if paths.is_empty() {
            resource_warning(name, script, "no file matches it");
            continue;
        }
        for relative in paths.iter() {
            let file = relative.to_string_lossy();
            let result = if file.contains(".lua") {
                if native_lua {
                    continue;
                }
                let reference = if script.starts_with('@') {
                    script.to_owned()
                } else {
                    shared_scripts::local_reference(name, relative)
                };
                scripts.invalidate();
                exec_file(&lua, &root, &root.join(relative), &reference)
            } else if let Some(host) = &mut node
                && file.ends_with(".js")
            {
                let _entered = script_host::enter(&lua);
                scripts.invalidate();
                host.load(&file).map(drop)
            } else {
                continue;
            };
            if let Err(error) = result {
                crate::console::line(
                    &format!("script:{name}"),
                    format_args!("{error:#}\nFailed to load script {script}."),
                    true,
                );
            }
        }
    }
    if lua.gc_is_running() {
        lua.gc_collect()?;
    }
    Ok(lua)
}

fn resource_warning(name: &str, script: &str, reason: &str) {
    crate::console::line(
        &format!("resources:{name}"),
        format_args!("Warning: could not find server_script `{script}`: {reason}"),
        true,
    );
}

fn protected_resource(resource: &ResourceDefinition) -> Result<bool> {
    match std::fs::symlink_metadata(resource.root.join(".fxap")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("could not check Asset Escrow metadata"),
        Ok(_) => Ok(true),
    }
}

struct StartupScripts<'a> {
    definition: &'a ResourceDefinition,
    patterns: HashMap<String, Rc<[PathBuf]>>,
    cached: usize,
}

impl<'a> StartupScripts<'a> {
    fn new(definition: &'a ResourceDefinition) -> Self {
        Self {
            definition,
            patterns: HashMap::new(),
            cached: 0,
        }
    }

    fn invalidate(&mut self) {
        self.patterns.clear();
        self.cached = 0;
    }

    fn paths(
        &mut self,
        resources: &ScriptResources,
        script: &str,
    ) -> Result<(PathBuf, Rc<[PathBuf]>)> {
        let root = &self.definition.root;
        if let Some(paths) = self.patterns.get(script) {
            return Ok((root.clone(), paths.clone()));
        }
        let (base, paths) = startup_script_paths(resources, root, script)?;
        let paths: Rc<[PathBuf]> = paths.into();
        let cost = paths.len().max(1);
        if !script.starts_with('@') && script.contains(['*', '?']) && self.cached + cost <= 4096 {
            self.cached += cost;
            self.patterns.insert(script.to_owned(), paths.clone());
        }
        Ok((base, paths))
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
    build_vm(false)
}

#[cfg(test)]
fn test_vm() -> Result<Lua> {
    test_vm_for("probe", 1, &Rc::default(), &Rc::default())
}

#[cfg(test)]
fn test_vm_for(
    name: &str,
    instance: i32,
    references: &Rc<References>,
    events: &Rc<Events>,
) -> Result<Lua> {
    let lua = new_vm()?;
    let globals = lua.globals();
    globals.raw_set("Citizen", lua.create_table()?)?;
    globals.raw_set(
        "GetInstanceId",
        lua.create_function(move |_, ()| Ok(instance))?,
    )?;
    globals.raw_set("IsDuplicityVersion", lua.create_function(|_, ()| Ok(true))?)?;
    globals.raw_set(
        "GetNumResourceMetadata",
        lua.create_function(|_, _: mlua::MultiValue| Ok(0))?,
    )?;
    let owner = name.to_owned();
    globals.raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |_, ()| Ok(owner.clone()))?,
    )?;
    let citizen: Table = globals.raw_get("Citizen")?;
    citizen.raw_set(
        "Trace",
        lua.create_function(|_, text: String| {
            eprint!("{text}");
            Ok(())
        })?,
    )?;
    let empty = lua.create_function(|_, ()| Ok(()))?;
    for marker in ["InvokeNative", "ResultAsString"] {
        citizen.raw_set(marker, &empty)?;
    }
    msgpack::register(&lua)?;
    natives::register_events(&lua, &globals, name, references, events)?;
    scheduler::register(&lua)?;
    natives::vectors::register(&lua)?;
    runtime_helpers::register(&lua)?;
    json::register(&lua)?;
    system_files::run_scheduler(&lua)?;
    Ok(lua)
}

fn new_limited_vm() -> Result<Lua> {
    let lua = build_vm(true)?;
    lua.set_memory_limit(MAX_MANIFEST_MEMORY)?;
    lua.set_app_data(InstructionBudget(Cell::new(MAX_MANIFEST_INSTRUCTIONS)));
    lua.set_hook(instruction_triggers(), instruction_hook)?;
    Ok(lua)
}

fn build_vm(limited: bool) -> Result<Lua> {
    let libraries = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8;
    let lua = Lua::new_with(libraries, LuaOptions::default())?;
    lua.gc_set_mode(GcMode::Generational(GcGenParams::default()));
    lua.set_memory_limit(MAX_LUA_MEMORY)?;
    stock_functions::remember_base(&lua)?;
    let globals = lua.globals();
    for key in ["dofile", "loadfile"] {
        globals.raw_set(key, Value::Nil)?;
    }
    let charge_source = limited
        .then(|| {
            lua.create_function(|lua, bytes: u32| {
                charge_instruction_budget(lua, bytes.div_ceil(SOURCE_BYTES_PER_INSTRUCTION).max(1))
            })
        })
        .transpose()?;
    let check_budget = limited
        .then(|| lua.create_function(|lua, ()| charge_instruction_budget(lua, 0)))
        .transpose()?;
    let wrappers = lua.create_table()?;
    lua.set_named_registry_value("resource.traceback.wrappers", &wrappers)?;
    builtin::RESOURCE_BASE.load(&lua)?.call::<()>((
        charge_source,
        check_budget,
        MAX_LOAD_BYTES,
        lua.create_function(traceback::format)?,
        lua.create_function(error_value)?,
        wrappers,
    ))?;

    if limited {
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
    }

    Ok(lua)
}

fn error_value(lua: &Lua, value: Value) -> mlua::Result<Value> {
    if let Value::Error(error) = &value {
        return Ok(Value::String(lua.create_string(error_text(error))?));
    }
    Ok(value)
}

fn error_text(error: &mlua::Error) -> String {
    let mut cause = error;
    while let mlua::Error::CallbackError { cause: inner, .. } = cause {
        cause = inner;
    }
    let mlua::Error::RuntimeError(message) = cause else {
        return cause.to_string();
    };
    let end = message
        .find("\nstack traceback:\n")
        .unwrap_or(message.len());
    message[..end].to_owned()
}

fn instruction_triggers() -> HookTriggers {
    HookTriggers::new().every_nth_instruction(HOOK_INTERVAL)
}

fn instruction_hook(lua: &Lua, _: &mlua::debug::Debug) -> mlua::Result<VmState> {
    charge_instruction_budget(lua, HOOK_INTERVAL)?;
    Ok(VmState::Continue)
}

fn charge_instruction_budget(lua: &Lua, instructions: u32) -> mlua::Result<()> {
    let Some(remaining) = lua.app_data_ref::<InstructionBudget>() else {
        return Ok(());
    };
    let budget = remaining.0.get().saturating_sub(instructions);
    remaining.0.set(budget);
    if budget == 0 {
        return Err(mlua::Error::runtime("Lua instruction budget exceeded"));
    }
    Ok(())
}

fn exec_file(lua: &Lua, root: &Path, path: &Path, reference: &str) -> Result<()> {
    let source = read_script(root, path)?;
    exec_source(lua, path, Some(reference), source)
}

fn read_script(root: &Path, path: &Path) -> Result<Vec<u8>> {
    let file = crate::contained_file::open(root, path)
        .with_context(|| format!("could not resolve Lua file {}", path.display()))?
        .with_context(|| {
            format!(
                "Lua file {} is outside the resource directory",
                path.display()
            )
        })?;
    read_file(file, path, "Lua", MAX_SCRIPT_SOURCE_BYTES)
}

fn exec_source(lua: &Lua, path: &Path, reference: Option<&str>, source: Vec<u8>) -> Result<()> {
    let chunk_name = match reference {
        Some(reference) => format!("@{reference}"),
        None => format!("@{}", path.display()),
    };
    let _entered = script_host::enter(lua);
    if let Some(reference) = reference
        && let Some(function) = shared_scripts::load(lua, &chunk_name, &source)
    {
        return run_script(lua, function, reference);
    }
    let chunk = lua
        .load(source)
        .set_name(chunk_name)
        .set_mode(ChunkMode::Text);
    if let Some(reference) = reference {
        chunk
            .into_function()
            .map_err(|error| parse_error(lua, reference, &error))
            .and_then(|function| run_script(lua, function, reference))
    } else {
        chunk
            .exec()
            .with_context(|| format!("could not execute Lua file {}", path.display()))
    }
}

fn run_script(lua: &Lua, function: Function, reference: &str) -> Result<()> {
    scheduler::run_immediate(lua, Value::Function(function))
        .map(drop)
        .with_context(|| format!("Error loading script {reference}"))
}

fn parse_error(lua: &Lua, reference: &str, error: &mlua::Error) -> anyhow::Error {
    let resource = script_host::current(lua).map_or_else(String::new, |host| host.name.to_string());
    let text = error.to_string();
    let text = text.strip_prefix("syntax error: ").unwrap_or(&text);
    anyhow::anyhow!("Error parsing script {reference} in resource {resource}: {text}")
}

fn read_source(path: &Path, language: &str, limit: u64) -> Result<Vec<u8>> {
    #[cfg(not(windows))]
    ensure!(
        path.is_file(),
        "{language} source {} is not a regular file",
        path.display()
    );
    let file = File::open(path)
        .with_context(|| format!("could not open {language} file {}", path.display()))?;
    read_file(file, path, language, limit)
}

fn read_file(file: File, path: &Path, language: &str, limit: u64) -> Result<Vec<u8>> {
    let metadata = file
        .metadata()
        .with_context(|| format!("could not inspect {language} file {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "{language} source {} is not a regular file",
        path.display()
    );
    let mut source = Vec::with_capacity(metadata.len().min(limit) as usize + 1);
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
mod tests;
