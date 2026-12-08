use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use tokio::sync::mpsc;

use crate::{
    config::{ConsoleInput, ResourceCommand, ServerConfig, SharedStartupState, StartupCommand},
    resources::ResourceCatalog,
    server::{
        CustomResources, IncomingEvent, PlayerSnapshot, ScriptWorld, ServerEvent, Sessions,
        WorldEvent,
    },
};

use super::{
    ResourceState, ScriptResources, StartedResource,
    administration::{CommandRequest, Effect},
    manifest::admission::{Admission, Dependencies},
    natives::{self, build_tasks::BuildState, kvp::KvpStore},
    scheduler, start_resource,
};

const TICK: Duration = Duration::from_millis(15);
const COLSHAPE_TICK: Duration = Duration::from_millis(50);
const MAX_DEPENDENCY_DEPTH: usize = 128;

pub(crate) struct ScriptRuntime {
    pub(super) resources: Vec<StartedResource>,
    registry: Rc<ScriptResources>,
    state: SharedStartupState,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
    kvp_store: Rc<KvpStore>,
    dependencies: Dependencies,
    pending_builds: BTreeSet<String>,
    notifications: VecDeque<(&'static [u8], String)>,
    resource_revision: u64,
    client_packages: CustomResources,
    outbound_replies: mpsc::UnboundedReceiver<natives::outbound_http::Completed>,
    quit_reason: Option<String>,
    next_colshape_tick: Instant,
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
        let (outbound_reply, outbound_replies) = mpsc::unbounded_channel();
        let registry = Rc::new(ScriptResources::new(
            catalog,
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
        let mut runtime = Self {
            resources: Vec::new(),
            registry,
            write_permissions: Rc::new(config.resource_write_permissions.clone()),
            kvp_store: Rc::new(KvpStore::new(&config.server_root, Arc::clone(&state))),
            state,
            dependencies: Dependencies::default(),
            pending_builds: BTreeSet::new(),
            notifications: VecDeque::new(),
            resource_revision: 0,
            client_packages: CustomResources::default(),
            outbound_replies,
            quit_reason: None,
            next_colshape_tick: Instant::now(),
        };

        for name in &config.start_resources {
            runtime.start_requested(config, name);
            runtime.apply_commands(config, false);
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
                runtime.registry.admin.terminal(input.clone());
                runtime.apply_commands(config, false);
                if runtime.quit_reason.is_some() {
                    break;
                }
            }
        }
        Ok(runtime)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let started: HashSet<_> = self
            .resources
            .iter()
            .map(|resource| resource.name.as_str())
            .collect();
        self.registry
            .registry
            .borrow()
            .order
            .names()
            .filter_map(|name| started.get(name).copied())
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub(crate) fn stop_all(&mut self) {
        while let Some(last) = self.resources.last() {
            let name = last.name.clone();
            if let Err(error) = self.stop_one(&name) {
                eprintln!("Couldn't stop resource {name}: {error:#}");
                break;
            }
        }
    }

    pub(crate) fn client_packages(&self) -> &CustomResources {
        &self.client_packages
    }

    pub(crate) async fn run(
        &mut self,
        config: &ServerConfig,
        mut commands: mpsc::Receiver<CommandRequest>,
        command_output: mpsc::Sender<(PlayerSnapshot, String)>,
        mut client_events: mpsc::Receiver<IncomingEvent>,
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
            let revision = self.resource_revision;
            let status_revision = crate::config::StartupState::read(&self.state).status_revision();
            let time = Instant::now();
            let deadline = self
                .resources
                .iter()
                .filter_map(|resource| scheduler::next_deadline(&resource._lua))
                .chain(
                    (self.registry.world.is_some() && self.registry.shapes.borrow().has_shapes())
                        .then_some(self.next_colshape_tick),
                )
                .chain((!self.notifications.is_empty()).then_some(time))
                .chain((!self.pending_builds.is_empty()).then_some(time + TICK))
                .chain(self.registry.http.pending().then_some(next_tick))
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
                        Some(CommandRequest::Terminal(line)) => {
                            self.reset_budgets();
                            for input in ConsoleInput::line(&line) {
                                self.registry.admin.terminal(input);
                                self.apply_commands(config, true);
                                if self.quit_reason.is_some() {
                                    break;
                                }
                            }
                        }
                        Some(CommandRequest::Player(player, line)) => {
                            self.reset_budgets();
                            if let Some(output) = self.registry.admin.player(&player, &line) {
                                let _ = command_output.try_send((player, output));
                            }
                            self.apply_commands(config, true);
                        }
                        None => console_open = false,
                    }
                }
                event = client_events.recv(), if network_open => {
                    if let Some(event) = event {
                        self.reset_budgets();
                        match event {
                            IncomingEvent::PlayerJoining { source, previous } => self.registry.events.trigger_joining(source, previous),
                            IncomingEvent::CardSubmission { source, data } => {
                                if let Err(error) = self.registry.events.submit_card(source, &data) {
                                    eprintln!("could not dispatch card submission: {error:#}");
                                }
                            }
                            IncomingEvent::Connecting(request) => self.registry.events.trigger_connecting(request),
                            IncomingEvent::Resource(event) => self.registry.events.trigger_network(&event),
                            IncomingEvent::Game { name, arguments, relay } => {
                                if relay.source.id().is_some()
                                    && self.registry.events.trigger_game(name, &arguments)
                                    && let Some(server) = &self.registry.server_events
                                {
                                    let _ = server.try_send(ServerEvent::RelayGame(relay));
                                }
                            }
                        }
                        self.apply_commands(config, true);
                    } else {
                        network_open = false;
                    }
                }
                request = http_requests.recv(), if http_open => {
                    if let Some(request) = request {
                        let started = self.registry.exact(&request.resource).is_some_and(|resource| {
                            resource.status.state.get() == ResourceState::Started
                        });
                        if let Err(error) = self.registry.http.start(request, &self.registry.references, started) {
                            eprintln!("Resource HTTP request could not be dispatched: {error:#}");
                        }
                        self.apply_commands(config, true);
                    } else {
                        http_open = false;
                    }
                }
                reply = self.outbound_replies.recv() => {
                    if let Some(reply) = reply {
                        if let Err(error) = self.registry.outbound_http.complete(reply, &self.registry.events) {
                            eprintln!("Outbound script HTTP response could not be delivered: {error:#}");
                        }
                        self.apply_commands(config, true);
                    }
                }
                () = wait_for_world(self.registry.world.as_ref()) => {
                    self.dispatch_world_events();
                    self.apply_commands(config, true);
                    tokio::task::yield_now().await;
                }
                () = wait_for_tick(deadline) => {
                    let started = Instant::now();
                    self.tick(config, &metrics);
                    self.registry.http.poll(&self.registry.references, Instant::now());
                    self.apply_commands(config, true);
                    metrics.observe_loop(crate::metrics::Loop::Main, started.elapsed());
                    let finished = Instant::now();
                    next_tick = finished + TICK;
                    idle_tick = finished + Duration::from_millis(50);
                    tokio::task::yield_now().await;
                }
            }
            if self.resource_revision != revision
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
        self.reset_budgets();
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
                        eprintln!("could not dispatch entityCreated: {error:#}");
                    }
                }
                WorldEvent::ServerCreated(handle) => {
                    if let Err(error) = self.registry.events.trigger_args(
                        b"serverEntityCreated",
                        [mlua::Value::Integer(i64::from(handle))],
                    ) {
                        eprintln!("could not dispatch serverEntityCreated: {error:#}");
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
                        eprintln!("could not dispatch player scope event: {error:#}");
                    }
                }
                WorldEvent::Removed(handle) => {
                    if let Err(error) = self
                        .registry
                        .events
                        .trigger_args(b"entityRemoved", [mlua::Value::Integer(i64::from(handle))])
                    {
                        eprintln!("could not dispatch entityRemoved: {error:#}");
                    }
                }
                WorldEvent::StateBagWrite(update) => {
                    if let Err(error) = self.registry.state_bags.write_from_client(&update) {
                        eprintln!("could not dispatch client state bag write: {error:#}");
                    }
                }
            }
        }
    }

    fn apply_commands(&mut self, config: &ServerConfig, configured: bool) {
        for _ in 0..1024 {
            match self.registry.admin.take_effect() {
                Some(Effect::Resource(command)) => {
                    if let Err(error) = self.command(config, &command, configured) {
                        eprintln!("{error:#}");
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
        eprintln!("Console command execution limit exceeded.");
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
                eprintln!("could not dispatch colshape event: {error:#}");
            }
        }
    }

    fn tick(&mut self, config: &ServerConfig, metrics: &crate::metrics::Metrics) {
        self.registry.events.reap_connections();
        self.reset_budgets();
        let profiling = crate::config::StartupState::read(&self.state)
            .profiler
            .recording();
        if profiling {
            crate::config::StartupState::write(&self.state)
                .profiler
                .begin_frame();
        }
        for (event, name) in std::mem::take(&mut self.notifications) {
            self.notify(event, &name);
        }
        let now = Instant::now();
        self.dispatch_colshape_events(now);
        for resource in &self.resources {
            let _watch = crate::watchdog::resource(&resource.name, || "tick".into());
            let _span = crate::profiler::resource(&self.state, &resource.name, "tick");
            let started = Instant::now();
            if scheduler::tick(&resource._lua, &resource.name, now) {
                metrics.observe_resource(&resource.name, started.elapsed());
            }
        }
        if profiling
            && crate::config::StartupState::write(&self.state)
                .profiler
                .end_frame()
        {
            println!("Stopped the recording");
        }
        let pending: Vec<_> = self.pending_builds.iter().cloned().collect();
        for name in pending {
            match self.registry.references.build_tasks().poll(&name) {
                Ok(BuildState::Pending) => {}
                Ok(BuildState::Ready) => {
                    self.pending_builds.remove(&name);
                    if let Err(error) = self.start_one(config, &name, 0) {
                        eprintln!("Couldn't start resource {name}: {error:#}");
                    }
                }
                Err(error) => {
                    self.pending_builds.remove(&name);
                    eprintln!("Couldn't start resource {name}: {error:#}");
                }
            }
        }
    }

    fn command(
        &mut self,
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
                if let Err(error) = self.command_resource(config, command, &resource, configured) {
                    eprintln!("{error:#}");
                }
            }
            return Ok(());
        }
        self.command_resource(config, command, name, configured)
    }

    fn command_resource(
        &mut self,
        config: &ServerConfig,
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
                self.start_requested(config, requested);
                Ok(())
            }
            ResourceCommand::Ensure(_) if configured && running => {
                self.stop_one(&name)?;
                self.start_requested(config, requested);
                Ok(())
            }
            ResourceCommand::Start(_) | ResourceCommand::Ensure(_) => {
                self.start_requested(config, requested);
                Ok(())
            }
            ResourceCommand::Refresh => unreachable!("refresh has no resource"),
        }
    }

    fn start_requested(&mut self, config: &ServerConfig, requested: &str) {
        if let Err(error) = self.start_one(config, requested, 0) {
            eprintln!("Couldn't start resource {requested}: {error:#}");
        }
    }

    fn start_one(
        &mut self,
        config: &ServerConfig,
        requested: &str,
        depth: usize,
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
        if self.pending_builds.contains(name.as_ref()) {
            return Ok(StartOutcome::Deferred);
        }

        self.dependencies.remove_pending(&name);
        resource.status.set(ResourceState::Starting)?;
        let result = self.prepare_start(config, &name, &resource, depth);
        if !matches!(result, Ok(StartOutcome::Started)) {
            resource.status.set(ResourceState::Stopped)?;
            resource.status.own_lua_state.borrow_mut().take();
            self.dependencies.remove_dependant(&name);
            if result.is_err() {
                self.client_packages.stop(&name);
                self.registry.events.unregister(&name);
                self.registry.state_bags.unregister(&name);
                self.registry.convar_listeners.remove_resource(&name);
                self.registry.http.remove_resource(&name);
                self.registry.shapes.borrow_mut().remove_resource(&name);
                self.registry.outbound_http.remove_resource(&name);
                self.registry.admin.unregister(&name);
                self.registry.references.remove_resource(&name);
            }
        }
        result
    }

    fn prepare_start(
        &mut self,
        config: &ServerConfig,
        name: &str,
        resource: &super::ScriptResource,
        depth: usize,
    ) -> Result<StartOutcome> {
        ensure!(
            self.registry
                .events
                .trigger_resource(b"onResourceStarting", name)?,
            "onResourceStarting canceled"
        );
        let metadata = &resource.definition.metadata;
        if resource.definition.system
            && let Some(script) = metadata.scripts().find(|script| {
                [b".js".as_slice(), b".mjs", b".cjs"]
                    .iter()
                    .any(|extension| script.ends_with(extension))
            })
        {
            anyhow::bail!(
                "system resource {name} requires the JavaScript server runtime ({})",
                String::from_utf8_lossy(script)
            );
        }
        let state = Arc::clone(&self.state);
        let admission = Admission::new(config, &state, natives::supports_hash);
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
            match self.start_one(config, dependency, depth + 1) {
                Ok(StartOutcome::Started) => self.dependencies.record(&provider, name),
                outcome => {
                    self.dependencies.record_pending(&provider, name);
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
            self.pending_builds.insert(name.to_owned());
            return Ok(StartOutcome::Deferred);
        }

        if config.local_game {
            self.client_packages.start(name, &resource.definition)?;
        }
        let lua = start_resource(
            name,
            &resource.definition,
            Rc::clone(&self.registry),
            Arc::clone(&self.state),
            Rc::clone(&self.write_permissions),
            Rc::clone(&self.kvp_store),
        )?;
        self.resources.push(StartedResource {
            name: name.to_owned(),
            _lua: lua,
        });
        self.resource_revision = self.resource_revision.wrapping_add(1);
        self.notifications
            .push_back((b"onServerResourceStart", name.to_owned()));
        self.notify(b"onResourceStart", name);
        for dependant in self.dependencies.take_pending(name) {
            if let Err(error) = self.start_one(config, &dependant, depth + 1) {
                eprintln!("Couldn't start resource {dependant}: {error:#}");
            }
        }
        resource.status.set(ResourceState::Started)?;
        Ok(StartOutcome::Started)
    }

    fn stop_one(&mut self, name: &str) -> Result<()> {
        let mut seen = HashSet::new();
        let mut stack = vec![(name.to_owned(), false)];
        while let Some((name, stopping)) = stack.pop() {
            let Some(resource) = self.registry.exact(&name) else {
                continue;
            };
            if !stopping {
                if !seen.insert(name.clone()) {
                    continue;
                }
                self.dependencies.remove_pending(&name);
                if self.pending_builds.remove(&name) {
                    self.registry.references.remove_resource(&name);
                }
                if resource.status.state.get() == ResourceState::Stopped {
                    continue;
                }
                let dependants = self.dependencies.take_dependants(&name);
                stack.push((name, true));
                stack.extend(dependants.into_iter().rev().map(|name| (name, false)));
                continue;
            }

            self.notify(b"onResourceStop", &name);
            if let Some(index) = self
                .resources
                .iter()
                .position(|resource| resource.name == name)
            {
                scheduler::cancel_all(&self.resources[index]._lua);
                self.registry.events.unregister(&name);
                self.registry.state_bags.unregister(&name);
                self.registry.convar_listeners.remove_resource(&name);
                self.registry.http.remove_resource(&name);
                self.registry.shapes.borrow_mut().remove_resource(&name);
                self.registry.outbound_http.remove_resource(&name);
                self.registry.admin.unregister(&name);
                self.registry.references.remove_resource(&name);
                resource.status.set(ResourceState::Stopped)?;
                resource.status.own_lua_state.borrow_mut().take();
                self.resources.remove(index);
                crate::config::StartupState::read(&self.state)
                    .metrics
                    .remove_resource(&name);
                self.client_packages.stop(&name);
                self.resource_revision = self.resource_revision.wrapping_add(1);
            } else {
                resource.status.set(ResourceState::Stopped)?;
            }
            self.dependencies.remove_dependant(&name);
            self.notifications
                .push_back((b"onServerResourceStop", name));
        }
        Ok(())
    }

    fn refresh(&mut self, config: &ServerConfig) -> Result<()> {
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
        }
        self.registry.registry.borrow_mut().refresh(&catalog);
        self.registry
            .events
            .trigger_empty(b"onResourceListRefresh")?;
        println!("Refreshed resources.");
        Ok(())
    }

    fn notify(&self, event: &[u8], name: &str) {
        if let Err(error) = self.registry.events.trigger_resource(event, name) {
            eprintln!("resource {name:?} could not deliver lifecycle event: {error:#}");
        }
    }

    fn reset_budgets(&self) {
        for resource in &self.resources {
            scheduler::reset_budget(&resource._lua);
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
        assert_eq!(runtime.resources[0]._lua.globals().get::<u32>("runs")?, 1);
        runtime.resources[0]._lua.globals().set("runs", 9)?;
        for input in ConsoleInput::line("refresh; restart chat") {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands(&config, false);
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
        assert_eq!(runtime.resources[0]._lua.globals().get::<u32>("runs")?, 1);

        for name in ["monitor", "yarn", "webpack"] {
            let error = runtime
                .start_one(&config, name, 0)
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
        runtime.apply_commands(&config, false);
        assert!(runtime.resources.is_empty());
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
    assert(DoesEntityExist(entity))
    local id = NetworkGetNetworkIdFromEntity(entity)
    assert(id > 0 and NetworkGetEntityFromNetworkId(id) == entity)
    assert(GetEntityOrphanMode(entity) == 0)
    SetEntityOrphanMode(entity, 2)
end
assert(SetEntityRoutingBucket(car, 9) == nil)
assert(GetEntityRoutingBucket(car) == 9)
assert(CreateVehicleServerSetter('blista', 'automobile', 1e99, 0, 0, 0) == 0)
assert(observed == 0)

function finish_spawn_test()
    assert(observed == 9)
    local id = NetworkGetNetworkIdFromEntity(bike)
    assert(DeleteEntity(bike) == nil)
    assert(not DoesEntityExist(bike))
    assert(NetworkGetEntityFromNetworkId(id) == 0)
    assert(DoesEntityExist(car))
end
"#,
        )?;
        let catalog = ResourceCatalog::discover(root)?;
        let mut config = ServerConfig::default();
        config.server_root = root.to_path_buf();
        config.start_resources.push("spawn_test".to_owned());
        let runtime = ScriptRuntime::start_with_state(
            &catalog,
            &config,
            crate::config::StartupState::new(&config),
            None,
            None,
            Some(ScriptWorld::default()),
        )?;
        runtime.dispatch_world_events();
        let globals = runtime.resources[0]._lua.globals();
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
        let lua = &runtime.resources[0]._lua;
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
        let invalid_mode = globals
            .get::<mlua::Function>("SetEntityOrphanMode")?
            .call::<()>((valid, 3))
            .unwrap_err();
        assert!(
            invalid_mode
                .to_string()
                .contains("to an invalid orphan mode: 3")
        );
        globals
            .get::<mlua::Function>("finish_spawn_test")?
            .call::<()>(())?;
        Ok(())
    }
}
