use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use tokio::sync::mpsc;

use crate::{
    config::{
        ConsoleInput, ResourceCommand, ServerConfig, SharedStartupState, StartupCommand,
        StartupState,
    },
    resources::ResourceCatalog,
    server::{
        CustomResources, IncomingEvent, PlayerDrop, PlayerSnapshot, ScriptWorld, ServerEvent,
        Sessions, WorldEvent, registration::notices,
    },
};

use super::{
    ResourceState, ScriptResources, StartedResource,
    administration::{CommandRequest, Effect},
    manifest::admission::{Admission, Dependencies},
    natives::{self, build_tasks::BuildState, kvp::KvpStore},
    scheduler, start_resource,
};

#[cfg(test)]
mod managed_tests;

const TICK: Duration = Duration::from_millis(15);
const COLSHAPE_TICK: Duration = Duration::from_millis(50);
const MAX_DEPENDENCY_DEPTH: usize = 128;

pub(crate) struct ScriptRuntime {
    pub(super) lifecycle: Rc<ResourceLifecycle>,
    registry: Rc<ScriptResources>,
    state: SharedStartupState,
    outbound_replies: mpsc::UnboundedReceiver<natives::outbound_http::Completed>,
    quit_reason: Option<String>,
    configured: bool,
    next_colshape_tick: Instant,
}

pub(super) struct ResourceLifecycle {
    pub(super) resources: RefCell<Vec<Rc<StartedResource>>>,
    registry: Rc<ScriptResources>,
    state: SharedStartupState,
    kvp_store: Rc<KvpStore>,
    dependencies: RefCell<Dependencies>,
    pending_builds: RefCell<BTreeSet<String>>,
    notifications: RefCell<VecDeque<(&'static [u8], String)>>,
    resource_revision: Cell<u64>,
    managed: Option<crate::config::ManagedConfig>,
    database_url: crate::config::DatabaseUrl,
    local_oxmysql: bool,
    node_executable: Option<std::path::PathBuf>,
    node_versions: BTreeMap<String, std::path::PathBuf>,
    node_module_sha256: BTreeMap<String, String>,
    local_game: bool,
    local_onesync: bool,
    shutting_down: Cell<bool>,
    native_depth: Cell<usize>,
    stopping: RefCell<HashSet<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartOutcome {
    Started,
    Deferred,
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
            resources: RefCell::default(),
            registry: Rc::clone(&registry),
            state: Arc::clone(&state),
            kvp_store: Rc::new(KvpStore::new(&config.server_root, Arc::clone(&state))),
            dependencies: RefCell::default(),
            pending_builds: RefCell::default(),
            notifications: RefCell::default(),
            resource_revision: Cell::default(),
            managed: config.managed.clone(),
            database_url: config.database_url.clone(),
            local_oxmysql: config.local_oxmysql,
            node_executable: config.node_executable.clone(),
            node_versions: config.node_versions.clone(),
            node_module_sha256: config.node_module_sha256.clone(),
            local_game: config.local_game,
            local_onesync: config.local_onesync,
            shutting_down: Cell::default(),
            native_depth: Cell::default(),
            stopping: RefCell::default(),
        });
        registry.lifecycle.replace(Rc::downgrade(&lifecycle));
        let mut runtime = Self {
            lifecycle,
            registry,
            state,
            outbound_replies,
            quit_reason: None,
            configured: false,
            next_colshape_tick: Instant::now(),
        };

        for name in &config.start_resources {
            runtime.lifecycle.start_requested(name);
            runtime.apply_commands(config);
            if runtime.quit_reason.is_some() {
                return Ok(runtime);
            }
        }
        for command in &config.startup_commands {
            let input = match command {
                StartupCommand::Set { name, value, mode } => {
                    runtime
                        .registry
                        .admin
                        .update_convar(None, name, value, *mode);
                    None
                }
                StartupCommand::Assign(input) if runtime.registry.admin.handles(&input.name) => {
                    Some(input)
                }
                command => command.apply(&runtime.state),
            };
            if let Some(input) = input {
                if input.name == "add_filesystem_permission"
                    && let [source, operation, target] = input.args.as_slice()
                {
                    runtime
                        .registry
                        .set_file_permission(source, operation, target);
                    continue;
                }
                runtime.registry.admin.terminal(input.clone());
                runtime.apply_commands(config);
                if runtime.quit_reason.is_some() {
                    break;
                }
            }
        }
        runtime.on_initial_configuration();
        Ok(runtime)
    }

    fn on_initial_configuration(&mut self) {
        self.registry.state_bags.finish_startup();
        self.configured = true;
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = String> {
        let resources = self.lifecycle.resources.borrow();
        let started: HashSet<_> = resources
            .iter()
            .map(|resource| resource.name.as_str())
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

    pub(crate) fn client_packages(&self) -> CustomResources {
        self.registry.client_packages.borrow().clone()
    }

    fn nucleus_connected(&self, host: &str) {
        {
            let mut state = StartupState::write(&self.state);
            if state.convar(b"web_baseUrl").is_none() {
                state.set_convar(b"web_baseUrl", host.as_bytes());
            }
        }
        let url = format!("https://{host}/");
        crate::structured_trace::nucleus_connected(&url);
        if let Err(error) = self
            .registry
            .events
            .trigger_resource(b"_cfx_internal:nucleusConnected", &url)
        {
            crate::console::error!("Could not dispatch registration event: {error:#}");
        }
    }

    fn server_notices(&self, bytes: &[u8]) {
        let result = notices::process(
            bytes,
            &self.state,
            |name| {
                self.registry
                    .exact(name)
                    .is_some_and(|resource| resource.status.state.get() == ResourceState::Started)
            },
            |message| self.registry.admin.server_notice(message),
        );
        if let Err(error) = result {
            self.registry
                .admin
                .server_notice(&format!("Notice error: {error}\n"));
        }
    }

    pub(crate) fn player_dropped(&self, notice: PlayerDrop) {
        self.lifecycle.reset_budgets();
        if let Some(source) = notice.source() {
            self.registry.events.trigger_player_drop(
                source.into(),
                notice.reason.as_bytes(),
                notice.resource,
                notice.code,
            );
        }
    }

    pub(crate) async fn run(
        &mut self,
        config: &ServerConfig,
        mut commands: mpsc::Receiver<CommandRequest>,
        command_output: mpsc::Sender<(PlayerSnapshot, String)>,
        client_events: &mut mpsc::Receiver<IncomingEvent>,
        mut http_requests: mpsc::Receiver<crate::server::resource_http::Request>,
        mut publish: impl FnMut(&Self),
    ) -> String {
        let mut console_open = true;
        let mut network_open = true;
        let mut http_open = true;
        let metrics = crate::config::StartupState::read(&self.state)
            .metrics
            .clone();
        let mut next_tick = Instant::now();
        let mut idle_tick = next_tick + Duration::from_millis(50);
        loop {
            crate::watchdog::check_in();
            if let Some(reason) = self.quit_reason.take() {
                return reason;
            }
            let revision = self.lifecycle.resource_revision.get();
            let stream_revision = self.registry.client_packages.borrow().stream_revision();
            let status_revision = crate::config::StartupState::read(&self.state).status_revision();
            let time = Instant::now();
            let deadline = self
                .lifecycle
                .resources
                .borrow()
                .iter()
                .filter_map(|resource| {
                    let lua = resource.lua.as_ref().and_then(scheduler::next_deadline);
                    let managed = resource
                        .managed
                        .borrow()
                        .as_ref()
                        .and_then(super::managed::Host::deadline);
                    lua.into_iter().chain(managed).min()
                })
                .chain(
                    (self.registry.world.is_some() && self.registry.shapes.borrow().has_shapes())
                        .then_some(self.next_colshape_tick),
                )
                .chain((!self.lifecycle.notifications.borrow().is_empty()).then_some(time))
                .chain((!self.lifecycle.pending_builds.borrow().is_empty()).then_some(time + TICK))
                .chain(self.registry.http.pending().then_some(next_tick))
                .chain(
                    self.registry
                        .resource_scans
                        .pending()
                        .then_some(time + TICK),
                )
                .chain(std::iter::once(idle_tick))
                .chain(
                    crate::config::StartupState::read(&self.state)
                        .profiler
                        .recording()
                        .then_some(next_tick),
                )
                .min()
                .map(|deadline| deadline.max(next_tick));
            tokio::select! {
                command = commands.recv(), if console_open => {
                    match command {
                        #[cfg(windows)]
                        Some(CommandRequest::Fxdk(control)) => {
                            self.lifecycle.reset_budgets();
                            self.control_sdk(control);
                            self.apply_commands(config);
                        }
                        Some(CommandRequest::Terminal(line)) => self.console_line(config, &line),
                        Some(CommandRequest::Rcon(line, reply)) => {
                            let admin = Rc::clone(&self.registry.admin);
                            reply(admin.capture_console(|| self.console_line(config, &line)));
                        }
                        Some(CommandRequest::Player(player, line)) => {
                            self.lifecycle.reset_budgets();
                            if let Some(output) = self.registry.admin.player(&player, &line) {
                                let _ = command_output.try_send((player, output));
                            }
                            self.apply_commands(config);
                        }
                        None => console_open = false,
                    }
                }
                event = client_events.recv(), if network_open => {
                    if let Some(event) = event {
                        self.lifecycle.reset_budgets();
                        match event {
                            IncomingEvent::PlayerJoining { source, previous } => self.registry.events.trigger_joining(source, previous),
                            IncomingEvent::PlayerDropped(notice) => self.player_dropped(notice),
                            IncomingEvent::CardSubmission { source, data } => {
                                if let Err(error) = self.registry.events.submit_card(source, &data) {
                                    crate::console::error!("could not dispatch card submission: {error:#}");
                                }
                            }
                            IncomingEvent::Connecting(request) => self.registry.events.trigger_connecting(request),
                            IncomingEvent::Resource(event) => self.registry.events.trigger_network(&event),
                            IncomingEvent::NucleusConnected(host) => self.nucleus_connected(&host),
                            IncomingEvent::ServerNotices(bytes) => self.server_notices(&bytes),
                            IncomingEvent::Game { name, arguments, relay } => {
                                if relay.source.id().is_some()
                                    && self.registry.events.trigger_game(name, &arguments)
                                    && let Some(server) = &self.registry.server_events
                                {
                                    let _ = server.try_send(ServerEvent::RelayGame(relay));
                                }
                            }
                        }
                        self.apply_commands(config);
                    } else {
                        network_open = false;
                    }
                }
                request = http_requests.recv(), if http_open => {
                    if let Some(mut request) = request {
                        let mut resource = self.registry.exact(&request.resource);
                        if resource.is_none()
                            && let Some(name) = self.registry.http.match_name(&request.resource)
                        {
                            request.resource = name;
                            resource = self.registry.exact(&request.resource);
                        }
                        let started = resource.is_some_and(|resource| {
                            resource.status.state.get() == ResourceState::Started
                        });
                        if let Err(error) = self.registry.http.start(request, &self.registry.references, started, &self.state) {
                            crate::console::error!("Resource HTTP request could not be dispatched: {error:#}");
                        }
                        self.apply_commands(config);
                    } else {
                        http_open = false;
                    }
                }
                reply = self.outbound_replies.recv() => {
                    if let Some(reply) = reply {
                        if let Err(error) = self.registry.outbound_http.complete(reply, &self.registry.events) {
                            crate::console::error!("Outbound script HTTP response could not be delivered: {error:#}");
                        }
                        self.apply_commands(config);
                    }
                }
                () = wait_for_world(self.registry.world.as_ref()) => {
                    self.dispatch_world_events();
                    self.apply_commands(config);
                    tokio::task::yield_now().await;
                }
                () = std::future::ready(()), if self.lifecycle.resources.borrow().iter().any(|resource| resource.status.tick_requested.get()) => {
                    let requested: Vec<_> = self.lifecycle.resources.borrow().iter()
                        .filter(|resource| resource.status.tick_requested.replace(false))
                        .cloned()
                        .collect();
                    let now = Instant::now();
                    for resource in requested {
                        self.lifecycle.tick_resource(&resource, now, &metrics);
                    }
                    self.apply_commands(config);
                    tokio::task::yield_now().await;
                }
                () = wait_for_tick(deadline) => {
                    let started = Instant::now();
                    self.tick(&metrics);
                    self.registry.http.poll(&self.registry.references, Instant::now());
                    self.apply_commands(config);
                    metrics.observe_loop(crate::metrics::Loop::Main, started.elapsed());
                    let finished = Instant::now();
                    next_tick = finished + TICK;
                    idle_tick = finished + Duration::from_millis(50);
                    tokio::task::yield_now().await;
                }
            }
            if self.registry.events.dispatch_player_renames() {
                self.apply_commands(config);
            }
            if self.lifecycle.resource_revision.get() != revision
                || self.registry.client_packages.borrow().stream_revision() != stream_revision
                || crate::config::StartupState::read(&self.state).status_revision()
                    != status_revision
            {
                publish(self);
            }
        }
    }

    fn dispatch_world_events(&self) {
        let Some(world) = &self.registry.world else {
            return;
        };
        self.lifecycle.reset_budgets();
        for event in world.events() {
            match event {
                WorldEvent::Creating(handle) => {
                    if world.entity_for_handle(handle).is_none() {
                        continue;
                    }
                    let allowed = self
                        .registry
                        .events
                        .trigger_args(b"entityCreating", [mlua::Value::Integer(i64::from(handle))])
                        .unwrap_or(false);
                    if world.resolve_creation(handle, allowed)
                        && let Err(error) = self.registry.events.trigger_args(
                            b"entityCreated",
                            [mlua::Value::Integer(i64::from(handle))],
                        )
                    {
                        crate::console::error!("could not dispatch entityCreated: {error:#}");
                    }
                }
                WorldEvent::ServerCreated(handle) => {
                    if let Err(error) = self.registry.events.trigger_args(
                        b"serverEntityCreated",
                        [mlua::Value::Integer(i64::from(handle))],
                    ) {
                        crate::console::error!("could not dispatch serverEntityCreated: {error:#}");
                    }
                }
                WorldEvent::Scope {
                    observer,
                    player,
                    entered,
                } => {
                    if let Err(error) = self
                        .registry
                        .events
                        .trigger_scope(observer, player, entered)
                    {
                        crate::console::error!("could not dispatch player scope event: {error:#}");
                    }
                }
                WorldEvent::Removed(removed) => {
                    if let Err(error) = world.with_removed_entity(removed, |handle| {
                        self.registry.events.trigger_args(
                            b"entityRemoved",
                            [mlua::Value::Integer(i64::from(handle))],
                        )
                    }) {
                        crate::console::error!("could not dispatch entityRemoved: {error:#}");
                    }
                }
                WorldEvent::StateBagWrite(update) => {
                    if let Err(error) = self.registry.state_bags.write_from_client(&update) {
                        crate::console::error!(
                            "could not dispatch client state bag write: {error:#}"
                        );
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    fn control_sdk(&self, control: crate::server::fxdk::Control) {
        use crate::server::fxdk::{Action, Transition};
        let name = &control.name;
        let mut result = Transition::default();
        if let Some(resource) = self.registry.exact(name) {
            let running = || resource.status.state.get() == ResourceState::Started;
            let was_running = running();
            if matches!(control.action, Action::Stop | Action::Restart) {
                if let Err(error) = self.lifecycle.stop_one(name) {
                    crate::console::error!("FxDK could not stop {name:?}: {error:#}");
                }
                result.stopped = was_running && !running();
            }
            if matches!(control.action, Action::Start | Action::Restart) {
                let before = running();
                if let Err(error) = self.lifecycle.start_one(name, 0) {
                    crate::console::error!("FxDK could not start {name:?}: {error:#}");
                }
                result.started = !before && running();
            }
            result.success = match control.action {
                Action::Load(ref path) => {
                    resource.definition.root.canonicalize().is_ok_and(|root| {
                        root.to_string_lossy()
                            .trim_start_matches(r"\\?\")
                            .eq_ignore_ascii_case(path)
                    })
                }
                Action::Stop => !running(),
                Action::Start | Action::Restart => running(),
            };
        }
        let _ = control.reply.send(result);
    }

    fn console_line(&mut self, config: &ServerConfig, line: &str) {
        self.lifecycle.reset_budgets();
        for input in ConsoleInput::line(line) {
            self.registry.admin.terminal(input);
            self.apply_commands(config);
            if self.quit_reason.is_some() {
                break;
            }
        }
    }

    fn apply_commands(&mut self, config: &ServerConfig) {
        for _ in 0..1024 {
            match self.registry.admin.take_effect() {
                Some(Effect::Resource(command)) => {
                    if let Err(error) = self.lifecycle.command(config, &command, self.configured) {
                        crate::console::error!("{error:#}");
                    }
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
        self.lifecycle.reset_budgets();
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
        self.registry
            .resource_scans
            .deliver(&self.registry.references);
        let resources = self.lifecycle.resources.borrow().clone();
        for resource in resources {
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
                    if let Err(error) = self.lifecycle.start_one(&name, 0) {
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
        resource: &StartedResource,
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
            && let Err(error) = tick()
        {
            crate::console::error!("Node tick failed for {:?}: {error:#}", resource.name);
        }
        let mut events = None;
        let managed_failed = resource.managed.borrow_mut().as_mut().is_some_and(|host| {
            match host.tick() {
                Ok(Some(log)) => {
                    for line in log.lines() {
                        crate::console::managed(&resource.name, line);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    crate::console::error!(
                        "Managed tick failed for {:?}: {error:#}",
                        resource.name
                    );
                    return true;
                }
            }
            events = host.take_events(&resource.name);
            host.exited()
        });
        if let Some(batch) = events {
            for other in self.resources.borrow().iter() {
                if other.name != resource.name
                    && other.active.get()
                    && let Some(host) = other.managed.borrow_mut().as_mut()
                    && !host.enqueue(&batch)
                {
                    crate::console::error!("Managed event queue full for {:?}", other.name);
                }
            }
        }
        if managed_failed
            || resource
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
        let _watch = crate::watchdog::resource(&resource.name, || "tick".into());
        let _span = crate::profiler::resource(&self.state, &resource.name, "tick");
        let started = Instant::now();
        if let Some(lua) = lua
            && scheduler::tick(lua, &resource.name, now)
        {
            metrics.observe_resource(&resource.name, started.elapsed());
        }
    }

    fn command(
        &self,
        config: &ServerConfig,
        command: &ResourceCommand,
        configured: bool,
    ) -> Result<()> {
        if configured {
            self.reset_budgets();
        }
        let name = match command {
            ResourceCommand::Refresh => return self.refresh(config),
            ResourceCommand::Start(name)
            | ResourceCommand::Ensure(name)
            | ResourceCommand::Stop(name)
            | ResourceCommand::Restart(name) => name,
        };
        if name.is_empty() {
            return Ok(());
        }
        if name.starts_with('[')
            && name.ends_with(']')
            && !matches!(command, ResourceCommand::Restart(_))
        {
            let resources = self
                .registry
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
                .collect::<BTreeSet<_>>();
            ensure!(
                !resources.is_empty(),
                "Couldn't find resource category {name}."
            );
            for resource in resources {
                if let Err(error) = self.command_resource(command, &resource, configured) {
                    crate::console::error!("{error:#}");
                }
            }
            return Ok(());
        }
        self.command_resource(command, name, configured)
    }

    fn command_resource(
        &self,
        command: &ResourceCommand,
        requested: &str,
        configured: bool,
    ) -> Result<()> {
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
            ResourceCommand::Ensure(_) if configured && running => {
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

        self.dependencies.borrow_mut().remove_pending(&name);
        resource.status.set(ResourceState::Starting)?;
        let result = self.prepare_start(&name, &resource, depth);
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
        for dependency in metadata.dependencies() {
            let Some(dependency) = admission
                .dependency(dependency)
                .map_err(anyhow::Error::msg)?
            else {
                continue;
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
        let errors = admission.manifest_errors(name, metadata);
        ensure!(errors.is_empty(), "{}", errors.join("\n"));
        if matches!(
            self.registry.references.build_tasks().poll(name)?,
            BuildState::Pending
        ) {
            self.pending_builds.borrow_mut().insert(name.to_owned());
            return Ok(StartOutcome::Deferred);
        }

        let protected = if let Some(service) = escrow {
            let mount = name.replace(' ', "_");
            ensure!(
                mount == name || self.registry.find(&mount).is_none(),
                "protected client resource name {mount:?} is already in use"
            );
            Some(service.start(
                name,
                &mount,
                &resource.definition.root,
                marked,
                metadata.entries(b"server_only").is_empty(),
            )?)
        } else {
            None
        };
        let managed = super::managed::start(
            self.managed.as_ref(),
            name,
            &resource.definition,
            &self.registry,
        )?;
        ensure!(
            name != "ox_core" || !self.local_oxmysql || self.local_game,
            "Ox Core requires local game mode"
        );
        let mut node = super::node::start(
            self.node_executable
                .as_deref()
                .map(|default| super::node::Runtime {
                    default,
                    versions: &self.node_versions,
                    database_url: self.database_url.0.as_deref(),
                }),
            self.node_module_sha256.get(name).map(String::as_str),
            self.local_oxmysql,
            &self.state,
            name,
            &resource.definition,
            &self.registry,
        )?;
        let lua = if native_lua && node.is_none() {
            None
        } else if metadata.scripts().next().is_some()
            || !metadata.entries(b"server_export").is_empty()
            || name == "monitor"
            || node.is_some()
            || managed.is_some()
        {
            let lua = start_resource(
                name,
                &resource.definition,
                Rc::clone(&self.registry),
                Arc::clone(&self.state),
                Rc::clone(&self.kvp_store),
                node.as_mut().filter(|host| !host.after_lua),
                native_lua,
            )?;
            if let Some(host) = node.as_mut().filter(|host| host.after_lua) {
                host.bind(&lua, &self.registry.state_bags.world)?;
            }
            Some(lua)
        } else {
            let _span = crate::profiler::resource(&self.state, name, "start");
            None
        };
        if self.local_game && protected.is_none() {
            self.registry
                .client_packages
                .borrow_mut()
                .start(name, &resource.definition)?;
        }
        self.resources.borrow_mut().push(Rc::new(StartedResource {
            protected: RefCell::new(protected),
            managed: RefCell::new(managed),
            active: Cell::new(true),
            name: name.to_owned(),
            lua,
            node: RefCell::new(node),
            status: Rc::clone(&resource.status),
        }));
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
        Ok(StartOutcome::Started)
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
                .position(|resource| resource.name == name)
                .map(|index| resources.remove(index))
        };
        if let Some(stopped) = stopped {
            stopped.active.set(false);
            stopped.protected.take();
            stopped.managed.take();
            stopped.node.take();
            if let Some(lua) = &stopped.lua {
                scheduler::cancel_all(lua);
            }
            self.unregister(name);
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

    fn refresh(&self, config: &ServerConfig) -> Result<()> {
        let catalog = ResourceCatalog::from_config(config)?;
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
        for name in moved {
            self.stop_one(&name)?;
            self.registry.client_packages.borrow_mut().stop(&name);
        }
        self.registry.registry.borrow_mut().refresh(&catalog);
        self.registry.snapshot_current.set(false);
        self.registry
            .events
            .trigger_empty(b"onResourceListRefresh")?;
        crate::console::info!("Refreshed resources.");
        Ok(())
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

    fn reset_budgets(&self) {
        for resource in self.resources.borrow().iter() {
            if let Some(lua) = &resource.lua {
                scheduler::reset_budget(lua);
            }
        }
    }
}

async fn wait_for_world(world: Option<&ScriptWorld>) {
    if let Some(world) = world {
        world.changed().await;
    } else {
        std::future::pending().await
    }
}

async fn wait_for_tick(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline.into()).await;
    } else {
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_preserves_enumeration_and_activates_new_server_scripts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mut config = ServerConfig::default();
        config.resources_dir = root.to_owned();
        config.start_resources = vec!["client".into(), "exporter".into()];
        let manifest = "fx_version 'cerulean'\ngame 'gta5'\n";
        for (name, declaration) in [
            ("client", "client_script 'main.lua'"),
            ("exporter", "server_export 'GetCurrentResourceName'"),
        ] {
            let path = root.join(name);
            std::fs::create_dir(&path)?;
            std::fs::write(
                path.join("fxmanifest.lua"),
                format!("{manifest}{declaration}"),
            )?;
        }
        let runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        let resources = runtime.lifecycle.resources.borrow().clone();
        assert!(resources[0].lua.is_none());
        let lua = resources[1].test_lua();
        lua.load("assert(GetNumResources()==2) first=GetResourceByFindIndex(0) assert(GetNumResources()==2)").exec()?;
        std::fs::create_dir(root.join("added"))?;
        std::fs::write(root.join("added/fxmanifest.lua"), manifest)?;
        std::fs::write(
            root.join("client/fxmanifest.lua"),
            format!("{manifest}server_script 'main.lua'"),
        )?;
        std::fs::write(
            root.join("client/main.lua"),
            "answer=exports.exporter:GetCurrentResourceName()",
        )?;
        runtime.lifecycle.stop_one("client")?;
        runtime.lifecycle.refresh(&config)?;
        lua.load("assert(GetResourceByFindIndex(0)==first and GetResourceByFindIndex(2)==nil) assert(GetNumResources()==3 and GetResourceByFindIndex(2)~=nil)").exec()?;
        runtime.lifecycle.start_one("client", 0)?;
        let active = runtime.lifecycle.resources.borrow();
        assert_eq!(
            active
                .last()
                .unwrap()
                .test_lua()
                .globals()
                .get::<String>("answer")?,
            "exporter"
        );
        Ok(())
    }

    #[test]
    fn startup_wait_resumes_after_the_other_scripts_have_started() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("waiter");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'first.lua', 'second.lua'}",
        )?;
        std::fs::write(
            resource.join("first.lua"),
            "stage = 1\nWait(0)\nassert(stage == 2)\nstage = 3",
        )?;
        std::fs::write(resource.join("second.lua"), "assert(stage == 1)\nstage = 2")?;
        let mut config = ServerConfig::default();
        config.start_resources.push("waiter".into());
        let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        let waiter = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
        assert_eq!(waiter.test_lua().globals().get::<i64>("stage")?, 2);
        runtime.tick(&crate::metrics::Metrics::default());
        assert_eq!(waiter.test_lua().globals().get::<i64>("stage")?, 3);
        Ok(())
    }

    #[test]
    fn delivers_watched_startup_writes_before_server_start_notifications() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let observer = root.join("observe");
        std::fs::create_dir(&observer)?;
        std::fs::write(
            observer.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
        )?;
        std::fs::write(
            observer.join("test.lua"),
            r#"
            GlobalState.initial = 1
            assert(GlobalState.initial == 1)
            local called, observed = 0, false
            AddStateBagChangeHandler("kept", "global", function(_, _, value)
                called = called + 1
                observed = GlobalState.kept == nil and value == 42
            end)
            GlobalState.kept = 42
            local cookie = AddStateBagChangeHandler("removed", "global", function() called = -1 end)
            GlobalState.removed = 4
            RemoveStateBagChangeHandler(cookie)
            GlobalState.other = 3
            assert(not GlobalState.kept and not GlobalState.removed and not GlobalState.other)
            AddEventHandler("onResourceStart", function()
                early = GlobalState.kept == nil and called == 0
            end)
            AddEventHandler("onServerResourceStart", function()
                ready = observed and GlobalState.kept == 42 and GlobalState.removed == 4 and GlobalState.other == 3 and called == 1
            end)
        "#,
        )?;
        let mut config = ServerConfig::default();
        config.start_resources.push("observe".into());
        let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        runtime.tick(&crate::metrics::Metrics::default());
        let resources = runtime.lifecycle.resources.borrow();
        resources[0]
            .test_lua()
            .load("assert(early and ready)")
            .exec()?;
        Ok(())
    }

    #[test]
    fn plain_assetpacks_start_but_protected_files_require_entitlement() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        for name in ["plain", "protected", "undeclared", "consumer"] {
            let resource = root.join(name);
            std::fs::create_dir(&resource)?;
            std::fs::write(
                resource.join("fxmanifest.lua"),
                "fx_version 'cerulean'\ngame 'gta5'\ndependency '/assetpacks'",
            )?;
        }
        std::fs::write(root.join("protected/.fxap"), "")?;
        std::fs::write(root.join("undeclared/.fxap"), "invalid-test")?;
        std::fs::write(
            root.join("undeclared/fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        std::fs::write(root.join("undeclared/test.lua"), "imported = true")?;
        std::fs::write(root.join("consumer/local.lua"), "loaded = true")?;
        std::fs::write(
            root.join("consumer/fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'@undeclared/test.lua', 'local.lua'}",
        )?;
        let catalog = ResourceCatalog::discover(root)?;
        let runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
        runtime.lifecycle.start_one("plain", 0)?;
        for name in ["protected", "undeclared"] {
            let error = runtime
                .lifecycle
                .start_one(name, 0)
                .err()
                .context("unexpected protected start")?;
            assert!(format!("{error:#}").contains("entitlement"), "{error:#}");
            let (_, entry) = runtime.lifecycle.registry.find(name).unwrap();
            assert!(entry.status.state.get() == ResourceState::Stopped);
        }
        runtime.lifecycle.start_one("consumer", 0)?;
        let resources = runtime.lifecycle.resources.borrow();
        let consumer = resources.iter().find(|r| r.name == "consumer").unwrap();
        consumer
            .test_lua()
            .load(
                r#"
                assert(loaded and not imported)
                assert(LoadResourceFile("undeclared", ".fxap") == nil)
                assert(LoadResourceFile("undeclared", "test.lua") == nil)
                assert(not io.open("@undeclared/test.lua", "r"))
                assert(not SaveResourceFile("consumer", ".FXAP", "blocked", -1))
            "#,
            )
            .exec()?;
        Ok(())
    }

    #[test]
    fn local_oxmysql_rejects_an_unreviewed_pin_and_modified_source() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("oxmysql");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'build.js'",
        )?;
        let source = b"throw Error('must never execute')";
        std::fs::write(resource.join("build.js"), source)?;
        let catalog = ResourceCatalog::discover(root)?;
        for (hash, reason) in [
            (
                crate::scripting::node::script_digest(source),
                "reviewed OxMySQL",
            ),
            (
                "510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c".to_owned(),
                "SHA-256 mismatch",
            ),
        ] {
            let path = root.join("server.toml");
            std::fs::write(
                &path,
                format!(
                    "node_executable = '{}'\nlocal_oxmysql = true\n[node_module_sha256]\noxmysql = '{hash}'",
                    resource.join("build.js").display()
                ),
            )?;
            let config = ServerConfig::load(&path)?;
            let runtime = ScriptRuntime::start(&catalog, &config)?;
            let error = runtime
                .lifecycle
                .start_one("oxmysql", 0)
                .err()
                .context("unexpected database host")?;
            assert!(format!("{error:#}").contains(reason), "{error:#}");
            assert!(runtime.names().next().is_none());
        }
        Ok(())
    }

    #[test]
    fn ox_core_refuses_unreviewed_server_code_before_starting_node() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("ox_core");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.js'",
        )?;
        std::fs::write(
            resource.join("server.js"),
            "throw Error('must never execute')",
        )?;
        let catalog = ResourceCatalog::discover(root)?;
        let mut config = ServerConfig::default();
        config.local_game = true;
        config.node_executable = Some(resource.join("server.js"));
        config.local_oxmysql = true;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let error = runtime
            .lifecycle
            .start_one("ox_core", 0)
            .err()
            .context("unexpected Ox Core start")?;
        assert!(format!("{error:#}").contains("SHA-256 mismatch"));
        assert!(runtime.names().next().is_none());
        Ok(())
    }

    #[test]
    fn unavailable_server_runtimes_fail_closed_for_local_resources() -> Result<()> {
        let directory = tempfile::tempdir()?;
        for (name, script) in [
            ("explicit", "a.js"),
            ("glob", "*.*"),
            ("managed", "server.net.dll"),
        ] {
            let resource = directory.path().join(name);
            std::fs::create_dir(&resource)?;
            std::fs::write(
                resource.join("fxmanifest.lua"),
                format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
            )?;
            std::fs::write(resource.join("a.js"), "throw Error('disabled')")?;
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
        for name in ["explicit", "glob", "managed"] {
            let error = runtime
                .lifecycle
                .start_one(name, 0)
                .err()
                .context("unexpected start")?;
            assert!(error.to_string().contains("server runtime"), "{error:#}");
            assert!(runtime.names().next().is_none());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
    fn node_resource_exports() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("oxmysql");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nversion '2.14.4'\nserver_script 'build.js'",
        )?;
        let bundle = std::env::var_os("OXMYSQL_JS");
        let script = match &bundle {
            Some(path) => std::fs::read_to_string(path)?,
            None => r#"
                if (Object.keys(process.env).length || process.binding || process.getBuiltinModule) throw Error('process access');
                for (const operation of [require('fs').readFileSync, require('net').connect]) {
                    try { operation(); throw Error('access'); }
                    catch (error) { if (error.code !== 'ERR_ACCESS_DENIED') throw error; }
                }
                let ready = false;
                setTimeout(() => { ready = true; }, 0);
                exports('isReady', () => ready);
                exports('sum', (a, b) => a + b);
                exports('awaitConnection', () => new Promise(() => {}));
                exports('deferred', value => new Promise(resolve => setTimeout(resolve, 0, value)));
                exports('fail', () => new Promise((_, reject) => setTimeout(reject, 0, Error('rejected'))));
                exports('immediate', async () => false);
            "#.to_owned(),
        };
        let hash = crate::scripting::node::script_digest(script.as_bytes());
        std::fs::write(resource.join("build.js"), script)?;
        std::fs::create_dir(root.join("probe"))?;
        std::fs::write(
            root.join("probe/fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        std::fs::write(
            root.join("probe/probe.lua"),
            "function ready() return exports.oxmysql:isReady() end",
        )?;
        let config_path = root.join("server.toml");
        let executable = std::env::var("NODE_EXECUTABLE")?;
        std::fs::write(
            &config_path,
            format!(
                "node_executable = '{executable}'\nstart_resources = ['oxmysql', 'probe']\n[node_module_sha256]\noxmysql = '{hash}'"
            ),
        )?;
        let config = ServerConfig::load(&config_path)?;
        let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["oxmysql", "probe"]);
        let probe = Rc::clone(&runtime.lifecycle.resources.borrow()[1]);
        probe
            .test_lua()
            .load(
                r#"
            assert(ready() == false)
            Citizen.CreateThreadNow(function()
                waiting = true
                connected = pcall(function() return exports.oxmysql:awaitConnection() end)
            end)
            assert(waiting and connected == nil)
        "#,
            )
            .exec()?;
        if bundle.is_none() {
            probe
                .test_lua()
                .load(
                    r#"
                Citizen.CreateThreadNow(function()
                    local result = exports.oxmysql:deferred(6)
                    total = exports.oxmysql:sum(result, 2)
                    next_result = exports.oxmysql:deferred(12)
                end)
                Citizen.CreateThreadNow(function()
                    success = pcall(function() return exports.oxmysql:fail() end)
                end)
                Citizen.CreateThreadNow(function()
                    immediate = exports.oxmysql:immediate()
                end)
                assert(total == nil and success == nil and immediate == nil)
            "#,
                )
                .exec()?;
        }
        let metrics = crate::metrics::Metrics::default();
        runtime.tick(&metrics);
        if bundle.is_some() {
            std::thread::sleep(Duration::from_millis(1200));
            runtime.tick(&metrics);
            probe.test_lua().load("assert(ready() == false)").exec()?;
        } else {
            probe
                .test_lua()
                .load("assert(ready() == true); assert(total == 8); assert(success == false); assert(immediate == false)")
                .exec()?;
            runtime.tick(&metrics);
            probe
                .test_lua()
                .load(
                    r#"
                assert(next_result == 12)
                received = 0
                for index = 1, 63 do
                    Citizen.CreateThreadNow(function()
                        if exports.oxmysql:deferred(index) == index then received = received + 1 end
                    end)
                end
                Citizen.CreateThreadNow(function()
                    overflow = pcall(function() return exports.oxmysql:deferred(64) end)
                end)
                assert(overflow == false and received == 0)
            "#,
                )
                .exec()?;
            runtime.tick(&metrics);
            probe
                .test_lua()
                .load("assert(received == 63 and ready())")
                .exec()?;
        }
        probe.test_lua().load("assert(connected == nil)").exec()?;
        runtime.lifecycle.stop_one("oxmysql")?;
        probe.test_lua().load("assert(connected == false)").exec()?;
        std::fs::write(resource.join("build.js"), "throw Error('wrong digest')")?;
        let error = runtime
            .lifecycle
            .start_one("oxmysql", 0)
            .err()
            .expect("digest mismatch must fail");
        assert!(format!("{error:#}").contains("SHA-256 mismatch"));
        Ok(())
    }

    #[test]
    #[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
    fn node_resource_oxmysql_callbacks() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mysql = root.join("oxmysql");
        let probe = root.join("probe");
        std::fs::create_dir(&mysql)?;
        std::fs::create_dir(&probe)?;
        std::fs::write(
            mysql.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'fake.lua'",
        )?;
        std::fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.js'",
        )?;
        std::fs::write(
            mysql.join("fake.lua"),
            r#"
exports('query', function(sql, params, callback, name, returnErrors)
    assert(name == 'probe' and returnErrors)
    Citizen.SetTimeout(0, function()
        if sql == 'valid' then callback(params[1]) else callback(nil, 'rejected') end
    end)
end)
"#,
        )?;
        std::fs::write(
            probe.join("probe.js"),
            r#"
let success, failure;
exports.oxmysql.query('valid', [42], (value, error) => {
    if (error) throw Error(error);
    success = value;
}, GetCurrentResourceName(), true);
exports.oxmysql.query('invalid', null, (value, error) => {
    if (value != null) throw Error('unexpected database result');
    failure = error;
}, GetCurrentResourceName(), true);
exports('complete', () => success === 42 && failure === 'rejected');
"#,
        )?;
        let mut config = ServerConfig::default();
        config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
        config.start_resources = vec!["oxmysql".into(), "probe".into()];
        let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        let lua = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
        let metrics = crate::metrics::Metrics::default();
        for _ in 0..10 {
            runtime.tick(&metrics);
            if lua
                .test_lua()
                .load("return exports.probe:complete()")
                .eval::<bool>()?
            {
                return Ok(());
            }
        }
        anyhow::bail!("OxMySQL callbacks did not complete")
    }

    #[test]
    #[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
    fn node_resource_command() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let resource = directory.path().join("voice");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'mute.js', 'probe.lua'}",
        )?;
        let command = match std::env::var_os("PMA_MUTE_JS") {
            Some(path) => std::fs::read_to_string(path)?,
            None => r#"
                RegisterCommand('muteply', (source, args, raw) => {
                    if (raw !== 'muteply 7 1') throw Error('command text');
                    const id = Number(args[0]);
                    if (!exports[GetCurrentResourceName()].isValidPlayer(id)) return;
                    const mute = !MumbleIsPlayerMuted(id);
                    Player(id).state.muted = mute;
                    MumbleSetPlayerMuted(id, mute);
                    emit('pma-voice:playerMuted', id, source, mute, Number(args[1]));
                    setTimeout(() => { MumbleSetPlayerMuted(id, false); }, 1);
                    GlobalState.muteProbe = [id, mute];
                    const current = GlobalState.muteProbe;
                    if (current[0] !== id || current[1] !== mute) throw Error('shared state round trip');
                    const cancelled = setImmediate(() => { throw Error('cancelled immediate ran'); });
                    clearImmediate(cancelled);
                    setImmediate(value => GlobalState.set('immediateProbe', value, true), id);
                }, true);
            "#
            .to_owned(),
        };
        std::fs::write(resource.join("mute.js"), " ".repeat(1024 * 1024) + &command)?;
        std::fs::write(
            resource.join("probe.lua"),
            r#"
            local set_mute = MumbleSetPlayerMuted
            function MumbleSetPlayerMuted(id, value)
                if id == 7 then lastMute = value end
                return set_mute(id, value)
            end
            exports('isValidPlayer', function(id)
                if id == 7 then return {radio = 1} end
            end)
            AddEventHandler('pma-voice:playerMuted', function(id, caller, muted, seconds)
                received = id == 7 and caller == 0 and muted == true and seconds == 1
            end)
        "#,
        )?;
        let config_path = directory.path().join("server.toml");
        let executable = std::env::var("NODE_EXECUTABLE")?;
        std::fs::write(
            &config_path,
            format!("node_executable = '{executable}'\nstart_resources = ['voice']"),
        )?;
        let config = ServerConfig::load(&config_path)?;
        let mut runtime =
            ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
        let old = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
        for input in ConsoleInput::line("muteply 7 1") {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands(&config);
        old.test_lua()
            .load("assert(received); assert(lastMute == true)")
            .exec()?;
        let metrics = crate::metrics::Metrics::default();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            runtime.tick(&metrics);
            if old
                .test_lua()
                .load("return lastMute == false")
                .eval::<bool>()?
            {
                if std::env::var_os("PMA_MUTE_JS").is_none() {
                    old.test_lua()
                        .load("assert(GlobalState.muteProbe[1] == 7 and GlobalState.muteProbe[2]); assert(GlobalState.immediateProbe == 7)")
                        .exec()?;
                }
                return Ok(());
            }
        }
        anyhow::bail!("timed unmute did not reach MumbleSetPlayerMuted")
    }

    #[test]
    #[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
    fn node_resource_commonjs() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let demo = root.join("demo");
        let fixture = std::path::Path::new("tests/fixtures/commonjs_probe");
        fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
            std::fs::create_dir(to)?;
            for item in std::fs::read_dir(from)? {
                let item = item?;
                let dest = to.join(item.file_name());
                if item.file_type()?.is_dir() {
                    copy_tree(&item.path(), &dest)?;
                } else {
                    std::fs::copy(item.path(), dest)?;
                }
            }
            Ok(())
        }
        copy_tree(
            std::path::Path::new("tests/fixtures/npm_probe"),
            &root.join("packages"),
        )?;
        copy_tree(fixture, &demo)?;
        let unused = root.join("packages/node_modules/unused.js");
        std::fs::File::create(unused)?.set_len(4 * 1024 * 1024 + 1)?;
        let mut config = ServerConfig::default();
        config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
        config.start_resources.push("demo".into());
        let catalog = ResourceCatalog::discover(root)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["demo"]);
        runtime.lifecycle.start_one("packages", 0)?;
        assert!(runtime.names().any(|name| name == "packages"));
        runtime.lifecycle.stop_one("packages")?;
        runtime.lifecycle.stop_one("demo")?;
        std::fs::write(root.join("private.json"), "42")?;
        let entry = root.join("packages/server.js");
        for invalid in [
            "./node_modules/unused.js",
            "../private.json",
            "C:/private.json",
        ] {
            std::fs::write(&entry, format!("require('{invalid}');"))?;
            assert!(runtime.lifecycle.start_one("packages", 0).is_err());
        }
        std::fs::write(root.join("packages/loaded.json"), "42")?;
        std::fs::write(
            entry,
            "if (require('./loaded.json') !== 42) throw Error('restart');",
        )?;
        runtime.lifecycle.start_one("packages", 0)?;
        runtime.lifecycle.stop_one("packages")?;
        std::fs::write(demo.join("server/main.js"), "require('../../private.json')")?;
        assert!(runtime.lifecycle.start_one("demo", 0).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
    fn node_resource_lifecycle() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let resource = directory.path().join("demo");
        std::fs::create_dir_all(resource.join("server"))?;
        let provider = directory.path().join("provider");
        std::fs::create_dir(&provider)?;
        std::fs::write(
            provider.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        std::fs::write(
            provider.join("server.lua"),
            "exports('double', function(value) return value * 2 end)",
        )?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\ndependency 'provider'\nserver_script 'server/*.js'\nshared_script 'shared.js'",
        )?;
        std::fs::write(
            resource.join("shared.js"),
            "let count = 0; on('add', n => count += n)",
        )?;
        let server = resource.join("server/main.js");
        std::fs::write(
            &server,
            r#"
            if (typeof process !== 'undefined' || typeof bridge !== 'undefined') throw Error('host access');
            if (GetCurrentResourceName() !== 'demo' || GetGameName() !== 'fxserver' || !IsDuplicityVersion()) throw Error('identity');
            if (GetResourceState('provider') !== 'started' || exports.provider.double(21) !== 42) throw Error('dependency');
            if (GetHashKey('adder') !== -1216765807) throw Error('named native');
            if (Citizen.invokeNative('98eff6f1', 'adder', Citizen.resultAsInteger()) !== -1216765807) throw Error('raw native');
            if (Citizen.invokeNativeByHash(0, 0x3ac90869, 0, Citizen.resultAsInteger()) !== 0) throw Error('hash words');
            if (JSON.stringify(GetAllObjects()) !== '[]') throw Error('object native');
            if (JSON.stringify(GetEntityCoords(0)) !== '[0,0,0]') throw Error('vector native');
            try { GetGamePool(null); throw Error('missing native error'); }
            catch (error) { if (!error.message.includes('Argument at index 0 was null')) throw error; }
            if (Citizen.invokeNative(0x6ccd2564, 'sv_licensekey', 'fallback', Citizen.resultAsString()) !== 'fallback') throw Error('private convar access');
            for (const id of ['node:fs', 'process', 'net', 'child_process']) {
                try { require(id); throw Error('host access'); } catch (error) {
                    if (!error.message.startsWith('Unsupported Node module')) throw error;
                }
            }
            if (require('path').basename('folder/example.js') !== 'example.js') throw Error('path');
            emit('add', 3);
            on('onResourceStart', name => {
                if (GetResourceState(name) !== 'starting' || count !== 3) throw Error('startup');
                count++;
            });
            on('onServerResourceStart', name => {
                if (GetResourceState(name) !== 'started' || count !== 4) throw Error('started');
                if (GetHashKey('adder') !== -1216765807) throw Error('native during start event');
            });
            on('onResourceStop', name => console.log('stopping', name));
        "#,
        )?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let config_path = directory.path().join("server.toml");
        let executable = std::env::var("NODE_EXECUTABLE")?;
        std::fs::write(
            &config_path,
            format!("node_executable = '{executable}'\nstart_resources = ['demo']"),
        )?;
        let config = ServerConfig::load(&config_path)?;
        let mut runtime = ScriptRuntime::start(&catalog, &config)?;
        for command in ["restart demo", "stop demo"] {
            assert_eq!(runtime.names().collect::<Vec<_>>(), ["demo", "provider"]);
            let old = runtime
                .lifecycle
                .resources
                .borrow()
                .iter()
                .find(|resource| resource.name == "demo")
                .cloned()
                .context("demo resource did not start")?;
            assert!(old.node.borrow().is_some());
            for input in ConsoleInput::line(command) {
                runtime.registry.admin.terminal(input);
            }
            runtime.apply_commands(&config);
            assert!(old.node.borrow().is_none());
        }
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["provider"]);
        std::fs::write(&server, "setTick(() => { throw Error('tick failure') })")?;
        runtime.lifecycle.start_one("demo", 0)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let metrics = crate::metrics::Metrics::default();
        while runtime.names().any(|name| name == "demo") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            runtime.tick(&metrics);
        }
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["provider"]);
        for source in ["throw Error('failed')", "while (true) {}"] {
            std::fs::write(&server, source)?;
            assert!(runtime.lifecycle.start_one("demo", 0).is_err());
            assert_eq!(runtime.names().collect::<Vec<_>>(), ["provider"]);
        }
        Ok(())
    }

    #[test]
    fn configured_system_resources_follow_the_lua_lifecycle_and_reject_javascript() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let config_path = root.join("server.toml");
        std::fs::write(
            &config_path,
            "resources_dir = 'local'\nsystem_resources_dir = 'external'\nstart_resources = ['chat']",
        )?;
        let config = ServerConfig::load(&config_path)?;
        assert!(ResourceCatalog::from_config(&config).is_err());
        for (resource, manifest) in [
            ("local/chat", "server_script 'different.lua'"),
            ("citizen/system_resources/unused", ""),
            (
                "external/chat",
                "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
            ),
            ("external/monitor", "shared_script 'shared.js'"),
            ("external/yarn", "server_script 'builder.js'"),
            (
                "external/webpack",
                "dependency 'yarn'\nserver_script 'builder.js'",
            ),
        ] {
            let resource = root.join(resource);
            std::fs::create_dir_all(&resource)?;
            std::fs::write(resource.join("fxmanifest.lua"), manifest)?;
        }
        let chat = root.join("external/chat");
        std::fs::write(chat.join("server.lua"), "runs = (runs or 0) + 1")?;
        let catalog = ResourceCatalog::from_config(&config)?;
        assert!(catalog.resource("unused").is_none());
        assert_eq!(catalog.resource("chat").unwrap().root, chat.canonicalize()?);

        let mut runtime = ScriptRuntime::start_with_state(
            &catalog,
            &config,
            crate::config::StartupState::new(&config),
            None,
            None,
            None,
        )?;
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
        assert_eq!(
            runtime.lifecycle.resources.borrow()[0]
                .test_lua()
                .globals()
                .get::<u32>("runs")?,
            1
        );
        runtime.lifecycle.resources.borrow()[0]
            .test_lua()
            .globals()
            .set("runs", 9)?;
        for input in ConsoleInput::line("refresh; restart chat") {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands(&config);
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
        assert_eq!(
            runtime.lifecycle.resources.borrow()[0]
                .test_lua()
                .globals()
                .get::<u32>("runs")?,
            1
        );

        for name in ["monitor", "yarn", "webpack"] {
            let error = runtime
                .lifecycle
                .start_one(name, 0)
                .err()
                .context("unexpected start")?;
            assert!(
                error
                    .to_string()
                    .contains("requires the JavaScript server runtime")
            );
            let (_, resource) = runtime.registry.find(name).unwrap();
            assert_eq!(resource.status.state.get().as_str(), "stopped");
        }
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
        for input in ConsoleInput::line("stop chat") {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands(&config);
        assert!(runtime.lifecycle.resources.borrow().is_empty());
        assert_eq!(
            runtime
                .registry
                .find("chat")
                .unwrap()
                .1
                .status
                .state
                .get()
                .as_str(),
            "stopped"
        );
        Ok(())
    }

    #[test]
    fn runs_server_vehicle_natives_and_dispatches_creation_at_resource_startup() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("spawn_test");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        std::fs::write(
            resource.join("server.lua"),
            r#"
local observed = 0

AddEventHandler('serverEntityCreated', function(entity)
    local kind = GetEntityType(entity)
    assert(kind == 2 or kind == 3)
    assert(NetworkGetEntityOwner(entity) == -1)
    assert(GetEntityOrphanMode(entity) == 2)
    observed = observed + 1
end)

AddEventHandler('entityCreating', function()
    error('a server-owned entity must bypass the creation filter')
end)

local car = CreateVehicleServerSetter('blista', 'automobile', 25.25, -50.5, 64.0, 60.0)
local bike = CreateVehicleServerSetter(0x5C23C867, 'bike', 25.25, -50.5, 64.0, 60.0)
assert(car ~= 0 and bike ~= 0 and car ~= bike)
assert(GetVehicleType(car) == 'automobile')
assert(GetVehicleType(bike) == 'bike')
local object = CreateObjectNoOffset('prop_roadcone02a', 20.25, 30.875, 15.01, false, false, true)
assert(GetEntityType(object) == 3)
local entities = {car, bike, object}
for _, kind in ipairs({'boat', 'heli', 'plane', 'submarine', 'trailer', 'train'}) do
    local handle = CreateVehicleServerSetter(1, kind, 25.25, -50.5, 64.0, 60.0)
    assert(GetEntityType(handle) == 2)
    assert(GetVehicleType(handle) == kind)
    entities[#entities + 1] = handle
end
for _, entity in ipairs(entities) do
    assert(DoesEntityExist(entity) == 1)
    local id = NetworkGetNetworkIdFromEntity(entity)
    assert(id > 0 and NetworkGetEntityFromNetworkId(id) == entity)
    assert(GetEntityOrphanMode(entity) == 0)
    SetEntityOrphanMode(entity, 2)
end
assert(SetEntityRoutingBucket(car, 9) == nil)
assert(GetEntityRoutingBucket(car) == 9)
assert(CreateVehicleServerSetter('blista', 'automobile', 1e99, 0, 0, 0) == 0)
assert(observed == 0)

local removed = 0

AddEventHandler('entityRemoved', function(handle)
    assert(handle == bike)
    local id = NetworkGetNetworkIdFromEntity(handle)
    assert(id > 0 and NetworkGetEntityFromNetworkId(id) == 0)
    assert(DoesEntityExist(handle) == false)
    assert(GetEntityType(handle) == 2 and GetEntityModel(handle) == 0x5C23C867)
    assert(NetworkGetEntityOwner(handle) == -1 and NetworkGetFirstEntityOwner(handle) == -1)
    assert(GetEntityCoords(handle).x == 25.25)
    assert(HasEntityBeenMarkedAsNoLongerNeeded(handle) == 1)
    assert(GetEntityFromStateBagName('entity:' .. id) == handle)
    assert(Entity(handle).state.last == 'seen')
    removed = removed + 1
end)

function finish_spawn_test()
    assert(observed == 9)
    local id = NetworkGetNetworkIdFromEntity(bike)
    Entity(bike).state:set('last', 'seen', true)
    assert(DeleteEntity(bike) == nil)
    assert(DoesEntityExist(bike) == 1)
    assert(HasEntityBeenMarkedAsNoLongerNeeded(bike) == false)
    local found = false
    for _, entity in ipairs(GetAllVehicles()) do
        if entity == bike then found = true end
    end
    assert(found)
    return id
end

function verify_vehicle_removed(id)
    assert(removed == 1)
    assert(not pcall(GetEntityModel, bike))
    assert(GetEntityCoords(bike).x == 0)
    assert(Citizen.InvokeNative(0x1647F1CB, bike, Citizen.ResultAsVector()).x == 0)
    assert(GetEntityFromStateBagName('entity:' .. id) == 0)
    assert(GetStateBagValue('entity:' .. id, 'last') == nil)
    assert(DoesEntityExist(bike) == false)
    assert(Citizen.InvokeNative(0x3ac90869, bike) == false)
    assert(Citizen.InvokeNative(0x3ac90869, bike, Citizen.ResultAsInteger()) == 0)
    assert(NetworkGetEntityFromNetworkId(id) == 0)
    assert(DoesEntityExist(car) == 1)
end
"#,
        )?;
        let catalog = ResourceCatalog::discover(root)?;
        let mut config = ServerConfig::default();
        config.server_root = root.to_path_buf();
        config.start_resources.push("spawn_test".to_owned());
        let (world, mut process_world) = crate::server::test_onesync_world();
        let runtime = ScriptRuntime::start_with_state(
            &catalog,
            &config,
            crate::config::StartupState::new(&config),
            None,
            None,
            Some(world),
        )?;
        runtime.dispatch_world_events();
        let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
        let invalid_type = globals
            .get::<mlua::Function>("CreateVehicleServerSetter")?
            .call::<i32>((1, "spaceship", 0, 0, 0, 0))
            .unwrap_err();
        assert!(
            invalid_type
                .to_string()
                .contains("Invalid entity type spaceship")
        );
        let valid = globals
            .get::<mlua::Function>("CreateVehicleServerSetter")?
            .call::<i32>((1, "automobile", 0, 0, 0, 0))?;
        let resource = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
        let lua = resource.test_lua();
        let verify_remote_scene = lua.load(
            r#"
local handle = ...
local get = GetEntityRemoteSyncedScenesAllowed
local set = SetEntityRemoteSyncedScenesAllowed
assert(get(handle) == false)
assert(set(handle, true) == 0x7fedcafe)
assert(get(handle) == 1)
assert(set(handle, 'true') == 0x7fedcafe)
assert(get(handle) == 254)
assert(Citizen.InvokeNative(0xd3fc9d88, handle, 256, Citizen.ResultAsInteger()) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x91b38fb6, handle, Citizen.ResultAsInteger()) == 0)
assert(set(handle, {__data = 2}) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x91b38fb6, handle) == 2)
assert(set(handle, 1.0) == 0x7fedcafe)
assert(get(handle) == false)
"#,
        );
        verify_remote_scene.call::<()>(valid)?;
        for call in [
            "GetEntityRemoteSyncedScenesAllowed(111)",
            "SetEntityRemoteSyncedScenesAllowed(111, true)",
            "Citizen.InvokeNative(0x91b38fb6, 111)",
            "Citizen.InvokeNative(0xd3fc9d88, 111, true)",
        ] {
            let error = lua.load(call).exec().unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("Tried to access invalid entity: 111")
            );
        }
        for call in [
            "SetEntityIgnoreRequestControlFilter(111, true)",
            "Citizen.InvokeNative(0x9f7f8d36, 111, true)",
        ] {
            let error = lua.load(call).exec().unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("native 000000009f7f8d36: Tried to access invalid entity: 111")
            );
        }
        let invalid_mode = globals
            .get::<mlua::Function>("SetEntityOrphanMode")?
            .call::<()>((valid, 3))
            .unwrap_err();
        assert!(
            invalid_mode
                .to_string()
                .contains("to an invalid orphan mode: 3")
        );
        let id = globals
            .get::<mlua::Function>("finish_spawn_test")?
            .call::<i32>(())?;
        globals
            .get::<mlua::Function>("SetEntityOrphanMode")?
            .call::<()>((valid, 2))?;
        process_world();
        runtime.dispatch_world_events();
        globals
            .get::<mlua::Function>("verify_vehicle_removed")?
            .call::<()>(id)?;
        Ok(())
    }
}
