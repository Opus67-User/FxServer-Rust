mod advisories;
pub(super) mod dashboard;
mod event_loop;
mod performance;
mod waiting;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use tokio::sync::mpsc;

#[cfg(test)]
use crate::config::ConsoleInput;
use crate::{
    config::{ResourceCommand, ServerConfig, SharedStartupState, StartupCommand},
    resources::{ResourceCatalog, ResourceSources},
    server::{CustomResources, ResourceChange, ScriptWorld, ServerEvent, Sessions},
};

use super::{
    ResourceState, ScriptResources, StartedResource,
    administration::Effect,
    manifest::admission::{Admission, Dependencies},
    natives::{self, build_tasks::BuildState, kvp::KvpStore},
    scheduler, start_resource,
    tick_queue::TickQueue,
};

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod build_tests;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod performance_tests;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod world_tests;

const COLSHAPE_TICK: Duration = Duration::from_millis(50);
const MAX_DEPENDENCY_DEPTH: usize = 128;

pub(crate) struct ScriptRuntime {
    pub(super) lifecycle: Rc<ResourceLifecycle>,
    registry: Rc<ScriptResources>,
    state: SharedStartupState,
    outbound_replies: mpsc::UnboundedReceiver<natives::outbound_http::Completed>,
    quit_reason: Option<String>,
    next_colshape_tick: Instant,
    waiting: waiting::Commands,
    report: Option<performance::Report>,
}

pub(super) struct ResourceLifecycle {
    monitor: Cell<Option<Instant>>,
    pub(super) resources: RefCell<Vec<Rc<StartedResource>>>,
    ticks: Rc<RefCell<TickQueue>>,
    wake: Arc<tokio::sync::Notify>,
    registry: Rc<ScriptResources>,
    state: SharedStartupState,
    kvp_store: Rc<KvpStore>,
    dependencies: RefCell<Dependencies>,
    pending_builds: RefCell<BTreeSet<String>>,
    notifications: RefCell<VecDeque<(&'static [u8], String)>>,
    resource_revision: Cell<u64>,
    client_changes: RefCell<Vec<ResourceChange>>,
    server_root: std::path::PathBuf,
    node_executable: Option<std::path::PathBuf>,
    node_versions: BTreeMap<String, std::path::PathBuf>,
    node_module_sha256: BTreeMap<String, String>,
    local_game: bool,
    local_onesync: bool,
    shutting_down: Cell<bool>,
    native_depth: Cell<usize>,
    configured: Cell<bool>,
    sources: ResourceSources,
    stopping: RefCell<HashSet<String>>,
    advisories: advisories::Checker,
    online: bool,
    prepared: RefCell<waiting::Packages>,
    booted_nodes: RefCell<BTreeMap<String, super::node::Boot>>,
    several_nodes: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartOutcome {
    Started,
    Deferred,
}

enum StartAttempt {
    New,
    BuildCompleted,
}

impl ScriptRuntime {
    #[cfg(test)]
    pub(crate) fn start(catalog: &ResourceCatalog, config: &ServerConfig) -> Result<Self> {
        Self::start_with_state(
            catalog,
            config,
            crate::config::StartupState::new(config),
            None,
            None,
            None,
        )
    }

    pub(crate) fn start_with_state(
        catalog: &ResourceCatalog,
        config: &ServerConfig,
        state: SharedStartupState,
        sessions: Option<Sessions>,
        server_events: Option<mpsc::Sender<ServerEvent>>,
        world: Option<ScriptWorld>,
    ) -> Result<Self> {
        super::trusted_builds::run(catalog, config)?;
        let (outbound_reply, outbound_replies) = mpsc::unbounded_channel();
        let registry = Rc::new(ScriptResources::new(
            catalog,
            config,
            sessions,
            Arc::clone(&state),
            server_events,
            world,
            outbound_reply,
        ));
        let mut seen = HashSet::new();
        for name in &config.start_resources {
            ensure!(
                seen.insert(name.as_str()),
                "start_resources contains duplicate resource {name:?}"
            );
            ensure!(
                registry.find(name).is_some(),
                "start_resources refers to unknown resource {name:?}"
            );
        }
        let lifecycle = Rc::new(ResourceLifecycle {
            monitor: Cell::new(None),
            resources: RefCell::default(),
            ticks: Rc::default(),
            wake: Arc::default(),
            registry: Rc::clone(&registry),
            state: Arc::clone(&state),
            kvp_store: Rc::new(KvpStore::new(&config.server_root, Arc::clone(&state))),
            dependencies: RefCell::default(),
            pending_builds: RefCell::default(),
            notifications: RefCell::default(),
            resource_revision: Cell::default(),
            client_changes: RefCell::default(),
            server_root: config.server_root.clone(),
            node_executable: config.node_executable.clone(),
            node_versions: config.node_versions.clone(),
            node_module_sha256: config.node_module_sha256.clone(),
            local_game: config.local_game,
            local_onesync: config.local_onesync,
            shutting_down: Cell::default(),
            native_depth: Cell::default(),
            stopping: RefCell::default(),
            configured: Cell::default(),
            advisories: advisories::Checker::new(&config.server_root),
            online: config.online,
            prepared: RefCell::default(),
            booted_nodes: RefCell::default(),
            several_nodes: Cell::default(),
            sources: ResourceSources::new(config),
        });
        registry.lifecycle.replace(Rc::downgrade(&lifecycle));
        registry.admin.attach(Rc::downgrade(&lifecycle));
        let mut runtime = Self {
            lifecycle,
            registry,
            state,
            outbound_replies,
            quit_reason: None,
            next_colshape_tick: Instant::now(),
            waiting: waiting::Commands::default(),
            report: None,
        };

        let shared = super::shared_scripts::Session::start();
        runtime.lifecycle.prepare_startup(&config.start_resources);
        for name in &config.start_resources {
            runtime.lifecycle.start_requested(name);
            runtime.apply_commands();
            if runtime.quit_reason.is_some() {
                return Ok(runtime);
            }
        }
        let mut starting = Vec::new();
        for command in StartupCommand::flatten(&config.startup_commands) {
            match command {
                StartupCommand::Assign(input) => {
                    if let [resource] = input.args.as_slice() {
                        runtime.registry.admin.grant(&input.name, &[resource]);
                    }
                }
                StartupCommand::Console(input)
                    if matches!(input.name.as_str(), "start" | "ensure") =>
                {
                    starting.extend(input.args.first());
                }
                _ => {}
            }
        }
        runtime.lifecycle.prepare_startup(starting);
        runtime
            .registry
            .admin
            .begin_startup(&config.startup_commands);
        runtime.run_batches();
        runtime
            .registry
            .client_packages
            .borrow_mut()
            .finish_startup();
        for boot in runtime.lifecycle.booted_nodes.take().into_values() {
            boot.discard();
        }
        drop(shared);
        runtime.registry.admin.finish_startup();
        runtime.on_initial_configuration();
        Ok(runtime)
    }

    fn run_batches(&mut self) {
        while self.quit_reason.is_none() && self.registry.admin.step() {
            self.apply_commands();
        }
    }

    fn on_initial_configuration(&mut self) {
        self.registry.state_bags.finish_startup();
        crate::config::StartupState::write(&self.state).finish_configuration();
        self.lifecycle.configured.set(true);
        self.lifecycle.read_stopped_streams();
        self.lifecycle.advisories.start(self.lifecycle.online);
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = String> {
        let resources = self.lifecycle.resources.borrow();
        let started: HashSet<_> = resources
            .iter()
            .map(|resource| resource.name.as_ref())
            .collect();
        self.registry
            .registry
            .borrow()
            .order
            .names()
            .filter(|name| started.contains(name))
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub(crate) fn stop_all(&mut self) {
        self.lifecycle.shutting_down.set(true);
        self.registry.events.disconnect_clients();
        loop {
            let name = self
                .lifecycle
                .resources
                .borrow()
                .last()
                .map(|last| last.name.clone());
            let Some(name) = name else {
                break;
            };
            if let Err(error) = self.lifecycle.stop_one(&name) {
                crate::console::error!("Couldn't stop resource {name}: {error:#}");
                break;
            }
        }
    }

    pub(crate) fn resource_roots(&self) -> Vec<PathBuf> {
        self.names()
            .filter_map(|name| Some(self.registry.exact(&name)?.definition.root.clone()))
            .collect()
    }

    pub(crate) fn take_client_changes(&self) -> Vec<ResourceChange> {
        self.lifecycle.client_changes.take()
    }

    pub(crate) fn client_packages(&self) -> CustomResources {
        self.registry.client_packages.borrow().clone()
    }

    fn apply_commands(&mut self) {
        for _ in 0..1024 {
            match self.registry.admin.take_effect() {
                Some(Effect::Resource(command, principals)) => {
                    self.resource_command(command, principals);
                }
                Some(Effect::Quit(reason)) => {
                    self.quit_reason = Some(reason);
                    return;
                }
                None => return,
            }
        }
        while self.registry.admin.take_effect().is_some() {}
        crate::console::error!("Console command execution limit exceeded.");
    }

    fn dispatch_colshape_events(&mut self, now: Instant) {
        let Some(world) = &self.registry.world else {
            return;
        };
        if now < self.next_colshape_tick || !self.registry.shapes.borrow().has_shapes() {
            return;
        }
        self.next_colshape_tick = now + COLSHAPE_TICK;
        let events = self
            .registry
            .shapes
            .borrow_mut()
            .sample(world.colshape_samples());
        for (entity, shape, generation, enters) in events {
            if !self.registry.shapes.borrow().is_live(shape, generation) {
                continue;
            }
            let name = if enters {
                b"onColshapeEnter".as_slice()
            } else {
                b"onColshapeExit"
            };
            if let Err(error) = self.registry.events.trigger_args(
                name,
                [
                    mlua::Value::Integer(i64::from(entity)),
                    mlua::Value::Integer(i64::from(shape)),
                ],
            ) {
                crate::console::error!("could not dispatch colshape event: {error:#}");
            }
        }
    }

    fn tick(&mut self, metrics: &crate::metrics::Metrics) {
        self.registry.events.reap_connections();
        let newest = self.lifecycle.ticks.borrow().next_id();
        self.run_waiting_resource_command();
        self.read_changed_streams();
        if let (Some(world), Some(send)) = (&self.registry.world, &self.registry.server_events) {
            world.flush_blip_removals(send);
        }
        let profiling = crate::config::StartupState::read(&self.state)
            .profiler
            .recording();
        if profiling {
            crate::config::StartupState::write(&self.state)
                .profiler
                .begin_frame();
        }
        let notifications = self.lifecycle.notifications.take();
        for (event, name) in notifications {
            self.lifecycle.notify(event, &name);
        }
        let now = Instant::now();
        self.dispatch_colshape_events(now);
        self.registry.resource_scans.deliver();
        self.lifecycle.tick_advisories(now);
        let (resources, check_hosts) = if profiling {
            (self.lifecycle.resources.borrow().clone(), false)
        } else {
            let ticks = self.lifecycle.ticks.borrow();
            (ticks.ready(now, newest), ticks.has_hosts())
        };
        let remote = [&self.registry.csharp, &self.registry.protected];
        for name in remote.into_iter().flat_map(|host| host.tick(now)) {
            if let Err(error) = self.lifecycle.stop_one(&name) {
                crate::console::error!("Could not stop {name:?}: {error:#}");
            }
        }
        for resource in resources {
            if check_hosts && resource.sleeping_host(now) {
                continue;
            }
            self.lifecycle.tick_resource(&resource, now, metrics);
        }
        if profiling
            && crate::config::StartupState::write(&self.state)
                .profiler
                .end_frame()
        {
            crate::console::info!("Stopped the recording");
        }
        let pending: Vec<_> = self
            .lifecycle
            .pending_builds
            .borrow()
            .iter()
            .cloned()
            .collect();
        for name in pending {
            match self.registry.references.build_tasks().poll(&name) {
                Ok(BuildState::Pending) => {}
                Ok(BuildState::Ready) => {
                    self.lifecycle.pending_builds.borrow_mut().remove(&name);
                    if let Err(error) =
                        self.lifecycle
                            .start_attempt(&name, 0, StartAttempt::BuildCompleted)
                    {
                        crate::console::error!("Couldn't start resource {name}: {error:#}");
                    }
                }
                Err(error) => {
                    self.lifecycle.pending_builds.borrow_mut().remove(&name);
                    crate::console::error!("Couldn't start resource {name}: {error:#}");
                }
            }
        }
    }
}

impl StartedResource {
    fn sleeping_host(&self, now: Instant) -> bool {
        if self
            .status
            .registration
            .borrow()
            .as_ref()
            .is_none_or(|registration| registration.lua_ready(now))
        {
            return false;
        }
        let mut node = self.node.borrow_mut();
        if let Some(host) = node.as_mut()
            && (!host.sleeping(Instant::now()) || host.exited())
        {
            return false;
        }
        true
    }
}

impl ResourceLifecycle {
    pub(super) fn set_running(&self, caller: &str, target: &str, running: bool) -> bool {
        let Some((name, resource)) = self.registry.find(target) else {
            return false;
        };
        let depth = self.native_depth.get();
        if depth >= 32 || (running && self.shutting_down.get()) {
            return false;
        }
        let current = resource.status.state.get();
        if !running
            && (matches!(
                name.as_ref(),
                "spawnmanager"
                    | "mapmanager"
                    | "baseevents"
                    | "chat"
                    | "sessionmanager"
                    | "monitor"
            ) || name.as_ref() == caller
                || current == ResourceState::Starting
                || self.stopping.borrow().contains(name.as_ref())
                || self
                    .dependencies
                    .borrow()
                    .any_dependant(&name, |dependant| {
                        dependant == caller
                            || self.registry.exact(dependant).is_some_and(|entry| {
                                entry.status.state.get() == ResourceState::Starting
                            })
                    }))
        {
            return false;
        }
        self.native_depth.set(depth + 1);
        let result = if running {
            self.start_one(&name, 0)
                .map(|result| result == StartOutcome::Started)
        } else {
            self.stop_one(&name).map(|()| true)
        };
        self.native_depth.set(depth);
        match result {
            Ok(success) => success,
            Err(error) => {
                let action = if running { "start" } else { "stop" };
                crate::console::error!("Couldn't {action} resource {name}: {error:#}");
                false
            }
        }
    }

    fn tick_resource(
        &self,
        resource: &Rc<StartedResource>,
        now: Instant,
        metrics: &crate::metrics::Metrics,
    ) {
        if !resource.active.get() {
            return;
        }
        let tick = resource
            .node
            .borrow()
            .as_ref()
            .and_then(super::node::Host::tick);
        if let Some(tick) = tick
            && let Err(error) = {
                let _watch = crate::watchdog::tick(&resource.name);
                tick()
            }
        {
            crate::console::error!("Node tick failed for {:?}: {error:#}", resource.name);
        }
        if resource
            .node
            .borrow_mut()
            .as_mut()
            .is_some_and(super::node::Host::exited)
        {
            crate::console::error!("Resource host exited for {:?}", resource.name);
            if let Err(error) = self.stop_one(&resource.name) {
                crate::console::error!("Could not stop {:?}: {error:#}", resource.name);
            }
            return;
        }
        let lua = resource.lua.as_ref();
        if lua
            .and_then(scheduler::next_deadline)
            .is_none_or(|deadline| deadline > now)
            && !crate::config::StartupState::read(&self.state)
                .profiler
                .recording()
        {
            return;
        }
        let _watch = crate::watchdog::tick(&resource.name);
        let _span = crate::profiler::resource(&self.state, &resource.name, "tick");
        let cpu = self.monitor.get().map(|_| dashboard::cpu_ns());
        let started = Instant::now();
        if let Some(lua) = lua
            && scheduler::tick(lua, now)
        {
            let elapsed = started.elapsed();
            if let Some(before) = cpu {
                let mut sample = resource.sample.get();
                sample.cpu += dashboard::cpu_ns().saturating_sub(before);
                sample.ticks += 1;
                sample.peak_us = sample.peak_us.max(elapsed.as_micros());
                resource.sample.set(sample);
            }
            metrics.observe_resource(&resource.name, elapsed);
        }
    }

    fn running_script(&self, name: &str) -> bool {
        super::script_host::is_on_stack(name)
            || self.stopping.borrow().contains(name)
            || self
                .registry
                .exact(name)
                .is_some_and(|resource| resource.status.state.get() == ResourceState::Starting)
    }

    fn stops_running_script(&self, name: &str) -> bool {
        self.registry.find(name).is_some_and(|(name, _)| {
            self.running_script(&name)
                || self
                    .dependencies
                    .borrow()
                    .any_dependant(&name, |dependant| self.running_script(dependant))
        })
    }

    pub(super) fn disconnect(&self, player: u16) {
        if let Some(send) = &self.registry.server_events {
            let _ = send.try_send(ServerEvent::Disconnect(player));
        }
    }

    pub(super) fn events(&self) -> &natives::events::Events {
        &self.registry.events
    }

    pub(super) fn run_from_script(&self, command: &ResourceCommand) -> bool {
        let deferred = match command {
            ResourceCommand::Start(_) => false,
            ResourceCommand::Refresh => match self.refresh(true) {
                Ok(done) => return done,
                Err(error) => {
                    crate::console::error!("{error:#}");
                    return true;
                }
            },
            ResourceCommand::Ensure(name)
            | ResourceCommand::Stop(name)
            | ResourceCommand::Restart(name) => {
                name.starts_with('[') || self.stops_running_script(name)
            }
        };
        if deferred || self.shutting_down.get() {
            return false;
        }
        if let Err(error) = self.command(command) {
            crate::console::error!("{error:#}");
        }
        true
    }

    fn command(&self, command: &ResourceCommand) -> Result<()> {
        let name = match command {
            ResourceCommand::Refresh => return self.refresh(false).map(drop),
            ResourceCommand::Start(name)
            | ResourceCommand::Ensure(name)
            | ResourceCommand::Stop(name)
            | ResourceCommand::Restart(name) => name,
        };
        if name.is_empty()
            && matches!(
                command,
                ResourceCommand::Start(_) | ResourceCommand::Stop(_)
            )
        {
            return Ok(());
        }
        if name.starts_with('[')
            && name.ends_with(']')
            && !matches!(command, ResourceCommand::Restart(_))
        {
            let resources = self.category(name);
            ensure!(
                !resources.is_empty(),
                "Couldn't find resource category {name}."
            );
            for resource in resources {
                if let Err(error) = self.command_resource(command, &resource) {
                    crate::console::error!("{error:#}");
                }
            }
            return Ok(());
        }
        self.command_resource(command, name)
    }

    fn category(&self, name: &str) -> BTreeSet<Rc<str>> {
        self.registry
            .registry
            .borrow()
            .entries
            .iter()
            .filter(|(_, resource)| {
                resource
                    .definition
                    .categories
                    .iter()
                    .any(|category| category == name)
            })
            .map(|(name, _)| Rc::clone(name))
            .collect()
    }

    fn command_resource(&self, command: &ResourceCommand, requested: &str) -> Result<()> {
        let (name, resource) = self
            .registry
            .find(requested)
            .with_context(|| format!("Couldn't find resource {requested}."))?;
        let running = resource.status.state.get() == ResourceState::Started;
        match command {
            ResourceCommand::Stop(_) => self.stop_one(&name),
            ResourceCommand::Restart(_) => {
                ensure!(running, "Can't restart a stopped resource.");
                self.stop_one(&name)?;
                self.start_requested(requested);
                Ok(())
            }
            ResourceCommand::Ensure(_) if self.configured.get() && running => {
                self.stop_one(&name)?;
                self.start_requested(requested);
                Ok(())
            }
            ResourceCommand::Start(_) | ResourceCommand::Ensure(_) => {
                self.start_requested(requested);
                Ok(())
            }
            ResourceCommand::Refresh => unreachable!("refresh has no resource"),
        }
    }

    fn start_requested(&self, requested: &str) {
        if let Err(error) = self.start_one(requested, 0) {
            crate::console::error!("Couldn't start resource {requested}: {error:#}");
        }
    }

    fn start_one(&self, requested: &str, depth: usize) -> Result<StartOutcome> {
        self.start_attempt(requested, depth, StartAttempt::New)
    }

    fn assemblies(
        &self,
        name: &str,
        scripts: &mut super::StartupScripts<'_>,
    ) -> Result<Vec<String>> {
        let definition = scripts.definition;
        let mut assemblies = Vec::new();
        let mut libraries = Vec::new();
        for declaration in definition.metadata.scripts() {
            let Ok(script) = std::str::from_utf8(declaration) else {
                continue;
            };
            if !super::csharp::assembly(script) && !script.ends_with('*') {
                continue;
            }
            let library = script
                .strip_prefix('@')
                .and_then(|reference| reference.split_once('/'))
                .map(|(library, _)| library);
            let (root, paths) = scripts.paths(&self.registry, script)?;
            for path in paths.iter() {
                let mut path = path.to_string_lossy().replace('\\', "/");
                if let Some(library) = library {
                    path = format!("@{library}/{path}");
                }
                if super::csharp::assembly(&path) && !assemblies.contains(&path) {
                    libraries.extend(library.map(|library| (library.to_owned(), root.clone())));
                    assemblies.push(path);
                }
            }
        }
        ensure!(
            assemblies.is_empty() || self.registry.node_permissions(name).csharp,
            "C# has full access to this computer. If you trust this resource, add this line to server.cfg before it starts: {} {name}",
            super::CSHARP_PERMISSION
        );
        for (library, root) in libraries {
            self.registry.csharp.library(&library, &root)?;
        }
        Ok(assemblies)
    }

    fn runs_other_node(&self, name: &str) -> bool {
        self.resources
            .borrow()
            .iter()
            .any(|resource| *resource.name != *name && resource.node.borrow().is_some())
    }

    fn boot_node(
        &self,
        name: &str,
        scripts: &mut super::StartupScripts<'_>,
        boot: Option<super::node::Boot>,
        ahead: bool,
    ) -> Result<Option<super::node::Boot>> {
        super::node::start(
            self.node_executable
                .as_deref()
                .map(|default| super::node::Runtime {
                    default,
                    server_root: &self.server_root,
                    versions: &self.node_versions,
                    permissions: self.registry.node_permissions(name),
                    files: self.registry.node_files(name),
                    wake: &self.wake,
                    ahead,
                    alone: !self.several_nodes.get() && !self.runs_other_node(name),
                }),
            self.node_module_sha256.get(name).map(String::as_str),
            name,
            scripts,
            &self.registry,
            boot,
        )
    }

    fn start_attempt(
        &self,
        requested: &str,
        depth: usize,
        attempt: StartAttempt,
    ) -> Result<StartOutcome> {
        ensure!(
            depth < MAX_DEPENDENCY_DEPTH,
            "resource dependency depth exceeds {MAX_DEPENDENCY_DEPTH}"
        );
        let (name, resource) = self
            .registry
            .find(requested)
            .with_context(|| format!("Couldn't find resource {requested}."))?;
        if resource.status.state.get() != ResourceState::Stopped {
            return Ok(StartOutcome::Started);
        }
        if self.pending_builds.borrow().contains(name.as_ref()) {
            return Ok(StartOutcome::Deferred);
        }

        crate::watchdog::check_in();
        self.dependencies.borrow_mut().remove_pending(&name);
        resource.status.set(ResourceState::Starting)?;
        let result = self.prepare_start(&name, &resource, depth, attempt);
        if !matches!(result, Ok(StartOutcome::Started)) {
            resource.status.own_lua_state.borrow_mut().take();
            resource.status.set(ResourceState::Stopped)?;
            self.dependencies.borrow_mut().remove_dependant(&name);
            if result.is_err() {
                self.registry.client_packages.borrow_mut().stop(&name);
                self.unregister(&name);
            }
        }
        result
    }

    fn prepare_start(
        &self,
        name: &str,
        resource: &super::ScriptResource,
        depth: usize,
        attempt: StartAttempt,
    ) -> Result<StartOutcome> {
        let marked = super::protected_resource(&resource.definition)?;
        let service = crate::config::StartupState::read(&self.state)
            .escrow
            .clone();
        let native_lua = service.as_ref().is_some_and(|s| s.runs_lua(name));
        let escrow = if marked || native_lua {
            let service = service.context(
                "Asset Escrow (.fxap) requires Cfx entitlement verification. The Rust host has no active svadhesive integration."
            )?;
            ensure!(
                native_lua || resource.definition.metadata.scripts().next().is_none(),
                "add this trusted Lua resource to escrow_lua_resources in server.toml"
            );
            Some(service)
        } else {
            None
        };
        ensure!(
            !self.blocked_by_advisory(name, resource),
            "blocked by a resource advisory"
        );
        ensure!(
            self.registry
                .events
                .trigger_resource(b"onResourceStarting", name)?,
            "onResourceStarting canceled"
        );
        let metadata = &resource.definition.metadata;
        for script in metadata.scripts() {
            if let Ok(script) = std::str::from_utf8(script) {
                super::node::check_runtime(
                    self.node_executable.is_some(),
                    name,
                    resource.definition.system,
                    script,
                )?;
            }
        }
        let state = Arc::clone(&self.state);
        let admission = Admission::new(self.local_onesync, &state, natives::supports_hash);
        let mut constraint_errors = Vec::new();
        for entry in metadata.dependencies() {
            let dependency = match admission.dependency(entry) {
                Ok(Some(dependency)) => dependency,
                Ok(None) => continue,
                Err(error) if entry.starts_with(b"/") => {
                    let index = constraint_errors.len() + 1;
                    constraint_errors.push(format!("{index:3}. {error}"));
                    continue;
                }
                Err(error) => return Err(anyhow::Error::msg(error)),
            };
            let (provider, _) = self.registry.find(dependency).with_context(|| {
                format!("Could not find dependency {dependency} for resource {name}.")
            })?;
            match self.start_one(dependency, depth + 1) {
                Ok(StartOutcome::Started) => self.dependencies.borrow_mut().record(&provider, name),
                outcome => {
                    self.dependencies
                        .borrow_mut()
                        .record_pending(&provider, name);
                    return outcome.with_context(|| {
                        format!("Could not start dependency {dependency} for resource {name}.")
                    });
                }
            }
        }
        ensure!(
            constraint_errors.is_empty(),
            "Resource '{name}' can't run:\n{}",
            constraint_errors.join("\n")
        );
        let errors = admission.manifest_errors(name, metadata);
        ensure!(errors.is_empty(), "{}", errors.join("\n"));
        if matches!(attempt, StartAttempt::New)
            && matches!(
                self.registry.references.build_tasks().poll(name)?,
                BuildState::Pending
            )
        {
            self.pending_builds.borrow_mut().insert(name.to_owned());
            return Ok(StartOutcome::Deferred);
        }

        let protected = if let Some(service) = escrow {
            let mount = name.replace(' ', "_");
            ensure!(
                mount == name || self.registry.find(&mount).is_none(),
                "protected client resource name {mount:?} is already in use"
            );
            ensure!(
                mount == name || !native_lua,
                "a protected resource with server scripts needs a folder name without spaces"
            );
            let imports = self.imports(metadata);
            for (library, root) in imports.values() {
                if !service.runs_lua(library) {
                    self.registry.protected.library(library, root)?;
                }
            }
            let root = &resource.definition.root;
            Some(service.stage(name, &mount, root, marked, &imports)?)
        } else {
            None
        };
        let mut scripts = super::StartupScripts::new(&resource.definition);
        let assemblies = self.assemblies(name, &mut scripts)?;
        let boot = self.booted_nodes.borrow_mut().remove(name);
        let mut node = self
            .boot_node(name, &mut scripts, boot, false)?
            .map(super::node::Boot::adopt);
        if node.is_some() {
            scripts.invalidate();
        }
        let mut prepared = None;
        let lua = if metadata.scripts().next().is_some()
            || !metadata.entries(b"server_export").is_empty()
            || name == "monitor"
            || node.is_some()
            || !assemblies.is_empty()
        {
            let concurrent = self.local_game
                && protected.is_none()
                && node.is_none()
                && assemblies.is_empty()
                && !self.prepared.borrow().contains(name);
            let preparation = concurrent
                .then(|| {
                    let packages = self.registry.client_packages.borrow();
                    packages.prepare(name, &resource.definition)
                })
                .flatten();
            let changes = crate::contained_file::changes();
            let lua = std::thread::scope(|scope| {
                let builder = preparation.and_then(|preparation| {
                    let watched = crate::watchdog::current();
                    std::thread::Builder::new()
                        .spawn_scoped(scope, || {
                            crate::watchdog::adopt(watched);
                            preparation.build()
                        })
                        .ok()
                });
                let lua = start_resource(
                    name,
                    &mut scripts,
                    Rc::clone(&self.registry),
                    Arc::clone(&self.state),
                    Rc::clone(&self.kvp_store),
                    node.as_mut(),
                    native_lua,
                );
                prepared = builder
                    .and_then(|builder| builder.join().ok()?.ok())
                    .filter(|_| crate::contained_file::changes() == changes);
                lua
            })?;
            Some(lua)
        } else {
            let _span = crate::profiler::resource(&self.state, name, "start");
            None
        };
        if let Some(lua) = lua.as_ref().filter(|_| !assemblies.is_empty()) {
            let metadata = super::csharp::metadata(metadata, assemblies);
            self.registry.csharp.start(
                &super::remote::Script {
                    name,
                    root: &resource.definition.root,
                    metadata: &metadata,
                    runs: false,
                },
                Some(lua),
            )?;
        }
        if let Some(asset) = &protected {
            let script = super::remote::Script {
                name: &asset.name,
                root: &asset.folder,
                metadata: &asset.metadata,
                runs: native_lua && lua.is_some(),
            };
            let lua = lua.as_ref().filter(|_| native_lua);
            self.registry.protected.start(&script, lua)?;
            if metadata.entries(b"server_only").is_empty() {
                asset.publish();
            }
        }
        if self.local_game && protected.is_none() {
            let prepared = prepared.or_else(|| self.prepared.borrow_mut().take(name));
            let mut packages = self.registry.client_packages.borrow_mut();
            match prepared.filter(|prepared| packages.accepts(name, prepared)) {
                Some(prepared) => packages.publish(name, prepared),
                None => packages.start(name, &resource.definition)?,
            }
        }
        let started = Rc::new(StartedResource {
            sample: Cell::default(),
            protected: RefCell::new(protected),
            active: Cell::new(true),
            name: name.into(),
            lua,
            node: RefCell::new(node),
            status: Rc::clone(&resource.status),
        });
        TickQueue::attach(&self.ticks, &started);
        self.resources.borrow_mut().push(started);
        self.record_client_change(name, resource, true);
        self.resource_revision
            .set(self.resource_revision.get().wrapping_add(1));
        self.notifications
            .borrow_mut()
            .push_back((b"onServerResourceStart", name.to_owned()));
        self.notify(b"onResourceStart", name);
        let dependants = self.dependencies.borrow_mut().take_pending(name);
        for dependant in dependants {
            if let Err(error) = self.start_one(&dependant, depth + 1) {
                crate::console::error!("Couldn't start resource {dependant}: {error:#}");
            }
        }
        resource.status.set(ResourceState::Started)?;
        if crate::console::styled() {
            crate::console::line("resources", format_args!("Started resource {name}"), false);
        }
        self.report_started(name, resource);
        Ok(StartOutcome::Started)
    }

    fn imports(&self, metadata: &super::manifest::Manifest) -> crate::escrow::Imports {
        let imports = metadata.scripts().filter_map(|script| {
            let script = std::str::from_utf8(script).ok()?;
            let (resource, _) = script.strip_prefix('@')?.split_once('/')?;
            let (name, found) = self.registry.find(resource)?;
            let root = found.definition.root.clone();
            Some((resource.to_owned(), (name.to_string(), root)))
        });
        imports.collect()
    }

    fn stop_one(&self, name: &str) -> Result<()> {
        let mut seen = HashSet::new();
        let mut stack = vec![(name.to_owned(), false)];
        while let Some((name, stopping)) = stack.pop() {
            let Some(resource) = self.registry.exact(&name) else {
                continue;
            };
            if !stopping {
                if self.stopping.borrow().contains(&name) || !seen.insert(name.clone()) {
                    continue;
                }
                self.dependencies.borrow_mut().remove_pending(&name);
                if self.pending_builds.borrow_mut().remove(&name) {
                    self.registry.references.remove_resource(&name);
                }
                if resource.status.state.get() == ResourceState::Stopped {
                    continue;
                }
                let dependants = self.dependencies.borrow_mut().take_dependants(&name);
                stack.push((name, true));
                stack.extend(dependants.into_iter().rev().map(|name| (name, false)));
                continue;
            }

            if resource.status.state.get() == ResourceState::Stopped {
                continue;
            }
            self.stopping.borrow_mut().insert(name.clone());
            let result = self.finish_stop(&name, &resource);
            self.stopping.borrow_mut().remove(&name);
            result?;
            self.dependencies.borrow_mut().remove_dependant(&name);
            self.notifications
                .borrow_mut()
                .push_back((b"onServerResourceStop", name));
        }
        Ok(())
    }

    fn finish_stop(&self, name: &str, resource: &super::ScriptResource) -> Result<()> {
        self.notify(b"onResourceStop", name);
        let stopped = {
            let mut resources = self.resources.borrow_mut();
            resources
                .iter()
                .position(|resource| resource.name.as_ref() == name)
                .map(|index| resources.remove(index))
        };
        if let Some(stopped) = stopped {
            stopped.active.set(false);
            self.ticks.borrow_mut().detach(&stopped);
            self.registry.csharp.stop(name);
            if let Some(asset) = stopped.protected.take() {
                self.registry.protected.stop(&asset.name);
            }
            stopped.node.take();
            if let Some(lua) = &stopped.lua {
                self.unregister(name);
                let finalized = {
                    let _entered = super::script_host::enter(lua);
                    let _watched = crate::watchdog::resource(name, || "__gc".to_owned());
                    super::native_functions::finalize_tables(lua)
                };
                if let Err(error) = finalized {
                    crate::console::error!("Could not run the finalizers of {name}: {error:#}");
                }
                scheduler::cancel_all(lua);
            }
            self.unregister(name);
            self.record_client_change(name, resource, false);
            resource.status.set(ResourceState::Stopped)?;
            resource.status.own_lua_state.borrow_mut().take();
            crate::config::StartupState::read(&self.state)
                .metrics
                .remove_resource(name);
            self.resource_revision
                .set(self.resource_revision.get().wrapping_add(1));
        } else {
            resource.status.set(ResourceState::Stopped)?;
        }
        self.registry.client_packages.borrow_mut().stop(name);
        if crate::console::styled() {
            crate::console::line("resources", format_args!("Stopped resource {name}"), false);
        }
        Ok(())
    }

    fn record_client_change(&self, name: &str, resource: &super::ScriptResource, started: bool) {
        if self.local_game
            && resource
                .definition
                .metadata
                .entries(b"server_only")
                .is_empty()
        {
            self.client_changes.borrow_mut().push(ResourceChange {
                name: name.to_owned(),
                started,
            });
        }
    }

    fn unregister(&self, name: &str) {
        self.registry.events.unregister(name);
        self.registry.state_bags.unregister(name);
        self.registry.convar_listeners.remove_resource(name);
        self.registry.http.remove_resource(name);
        self.registry.shapes.borrow_mut().remove_resource(name);
        self.registry.outbound_http.remove_resource(name);
        self.registry.admin.unregister(name);
        self.registry.references.remove_resource(name);
    }

    fn refresh(&self, from_script: bool) -> Result<bool> {
        let catalog = ResourceCatalog::refreshed(&self.sources, |name| {
            self.registry.exact(name).map(|r| Rc::clone(&r.definition))
        })?;
        let moved: Vec<_> = catalog
            .discovery_names()
            .filter(|name| {
                self.registry.exact(name).is_some_and(|existing| {
                    existing.definition.root
                        != catalog
                            .resource(name)
                            .expect("catalog discovery entry")
                            .root
                })
            })
            .map(str::to_owned)
            .collect();
        if from_script && moved.iter().any(|name| self.stops_running_script(name)) {
            return Ok(false);
        }
        for name in moved {
            self.stop_one(&name)?;
            self.registry.client_packages.borrow_mut().stop(&name);
        }
        self.registry.registry.borrow_mut().refresh(&catalog);
        self.registry.snapshot_current.set(false);
        self.registry
            .events
            .trigger_empty(b"onResourceListRefresh")?;
        if self.configured.get() {
            self.read_stopped_streams();
        }
        crate::console::info!("Refreshed resources.");
        Ok(true)
    }

    fn notify(&self, event: &[u8], name: &str) {
        if let Err(error) = self.registry.events.trigger_resource(event, name) {
            crate::console::line(
                &format!("script:{name}"),
                format_args!("resource {name:?} could not deliver lifecycle event: {error:#}"),
                true,
            );
        }
    }
}

#[test]
fn failed_cycle_leaves_new_dependant_running_alongside_existing_dependency() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (name, declarations) in [
        ("watch", ""),
        ("a", "dependencies {'b', '/server:38791'}"),
        ("b", "dependencies {'watch', 'a'}"),
    ] {
        let resource = root.join(name);
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!(
                "fx_version 'cerulean'\ngame 'gta5'\n{declarations}\nserver_script 'probe.lua'"
            ),
        )?;
        std::fs::write(
            resource.join("probe.lua"),
            r#"
            observed = {}
            function snapshot(event, name)
                observed[#observed + 1] = table.concat({
                    event, name, GetResourceState('a'), GetResourceState('b'), GetResourceState('watch')
                }, ':')
            end
            for _, event in ipairs({'onResourceStarting', 'onResourceStart', 'onResourceStop'}) do
                AddEventHandler(event, function(name) snapshot(event, name) end)
            end
            "#,
        )?;
    }
    let runtime =
        ScriptRuntime::start(&ResourceCatalog::discover(root)?, &ServerConfig::default())?;
    let lifecycle = &runtime.lifecycle;
    lifecycle.start_one("watch", 0)?;
    let watch = Rc::clone(&lifecycle.resources.borrow()[0]);
    watch.test_lua().load("observed = {}").exec()?;
    let error = lifecycle
        .start_one("a", 0)
        .err()
        .context("unexpected cycle start")?;
    assert_eq!(
        error.to_string(),
        "Resource 'a' can't run:\n  1. server needs to be 38791 or higher"
    );
    let resources = lifecycle.resources.borrow();
    assert_eq!(resources.len(), 2);
    assert!(Rc::ptr_eq(&watch, &resources[0]));
    assert_eq!(resources[1].name.as_ref(), "b");
    for (resource, expected) in [
        (
            &watch,
            concat!(
                "onResourceStarting:a:starting:stopped:started,",
                "onResourceStarting:b:starting:starting:started,",
                "onResourceStart:b:starting:starting:started,",
                "after:watch:stopped:started:started"
            ),
        ),
        (
            &resources[1],
            concat!(
                "onResourceStart:b:starting:starting:started,",
                "after:b:stopped:started:started"
            ),
        ),
    ] {
        let trace = resource
            .test_lua()
            .load("snapshot('after', GetCurrentResourceName()); return table.concat(observed, ',')")
            .eval::<String>()?;
        assert_eq!(trace, expected);
    }
    Ok(())
}
