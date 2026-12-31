use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::mpsc;

use crate::{
    config::StartupState,
    scripting::{ResourceState, administration::CommandRequest},
    server::{
        IncomingEvent, PlayerDrop, PlayerSnapshot, ScriptWorld, ServerEvent, WorldEvent,
        registration::notices,
    },
};

use super::ScriptRuntime;

const TICK: Duration = Duration::from_millis(15);
const RELAY_TIMEOUT: Duration = Duration::from_millis(250);

impl ScriptRuntime {
    pub(crate) fn http_body_ready(&self) -> std::sync::Arc<tokio::sync::Notify> {
        std::sync::Arc::clone(&self.registry.http.body_ready)
    }

    fn nucleus_connected(&self, host: &str) {
        {
            let mut state = StartupState::write(&self.state);
            if state.convar(b"web_baseUrl").is_none_or(<[u8]>::is_empty) {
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

    pub(crate) fn player_dropped(&self, mut notice: PlayerDrop) {
        if let Some(source) = notice.source() {
            let dispatch = || {
                self.registry.events.trigger_player_drop(
                    source.into(),
                    notice.reason.as_bytes(),
                    notice.resource,
                    notice.code,
                )
            };
            if let (Some(world), Some(ped)) = (&self.registry.world, notice.ped.take()) {
                world.with_departing_player(ped, dispatch);
            } else {
                dispatch();
            }
        }
        if let Some(world) = &self.registry.world {
            world.forget_dropped_player(notice.net_id());
        }
    }

    pub(crate) async fn run(
        &mut self,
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
        let mut hitch = crate::watchdog::Hitch::new("svMain");
        let wake = Arc::clone(&self.lifecycle.wake);
        self.open_configured_performance_page();
        loop {
            crate::watchdog::check_in();
            if let Some(reason) = self.quit_reason.take() {
                return reason;
            }
            if self
                .lifecycle
                .monitor
                .get()
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(5))
            {
                self.dashboard();
            }
            self.update_performance_page();
            let revision = self.lifecycle.resource_revision.get();
            let stream_revision = self.registry.client_packages.borrow().stream_revision();
            let status_revision = crate::config::StartupState::read(&self.state).status_revision();
            self.run_waiting_commands();
            if let Some(reason) = self.quit_reason.take() {
                return reason;
            }
            let time = Instant::now();
            let deadline = self
                .lifecycle
                .ticks
                .borrow()
                .deadline()
                .into_iter()
                .chain(
                    (self.registry.world.is_some() && self.registry.shapes.borrow().has_shapes())
                        .then_some(self.next_colshape_tick),
                )
                .chain((!self.lifecycle.notifications.borrow().is_empty()).then_some(time))
                .chain((!self.lifecycle.pending_builds.borrow().is_empty()).then_some(time + TICK))
                .chain(self.registry.csharp.deadline())
                .chain(self.registry.protected.deadline())
                .chain(self.registry.http.pending().then_some(next_tick))
                .chain((!self.waiting.is_empty()).then_some(next_tick))
                .chain(
                    self.registry
                        .resource_scans
                        .pending()
                        .then_some(time + TICK),
                )
                .chain(std::iter::once(idle_tick))
                .chain(self.registry.admin.next_command())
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
                        Some(CommandRequest::Terminal(line)) => match line.trim() {
                            "rustperf" => self.dashboard(),
                            "rustperf on" => {
                                self.lifecycle.monitor.set(Some(Instant::now()));
                                crate::console::info!("Live performance samples every 5s | rustperf off to stop");
                            }
                            "rustperf off" => {
                                self.dashboard();
                                self.lifecycle.monitor.set(None);
                            }
                            "rustperf page" => self.open_performance_page(),
                            "rustperf page off" => self.close_performance_page(),
                            _=>self.console_line(&line,true),
                        },
                        Some(CommandRequest::Rcon(line, reply)) => {
                            let admin = Rc::clone(&self.registry.admin);
                            reply(admin.capture_console(|| self.console_line(&line, false)));
                        }
                        Some(CommandRequest::Player(player, line)) => {
                            if let Some(output) = self.registry.admin.player(&player, &line) {
                                let _ = command_output.try_send((player, output));
                            }
                            self.apply_commands();
                        }
                        None => console_open = false,
                    }
                }
                event = client_events.recv(), if network_open => {
                    if let Some(event) = event {
                        match event {
                            IncomingEvent::PlayerJoining { source, previous } => {
                                self.registry.admin.refresh_fog_bypass(Some(source));
                                self.registry.events.trigger_joining(source, previous);
                            }
                            IncomingEvent::PlayerDropped(notice) => self.player_dropped(notice),
                            IncomingEvent::CardSubmission { source, data } => {
                                if let Err(error) = self.registry.events.submit_card(source, &data) {
                                    crate::console::error!("could not dispatch card submission: {error:#}");
                                }
                            }
                            IncomingEvent::Connecting(request) => self.registry.events.trigger_connecting(request, &self.registry.references),
                            IncomingEvent::Resource(event) => self.registry.events.trigger_network(&event),
                            IncomingEvent::NucleusConnected(host) => self.nucleus_connected(&host),
                            IncomingEvent::ServerNotices(bytes) => self.server_notices(&bytes),
                            IncomingEvent::ShotThroughWall { shooter, arguments } => {
                                if shooter.id().is_some() {
                                    self.registry.events.trigger_game(b"playerShotThroughWall", &arguments);
                                }
                            }
                            IncomingEvent::Game { name, arguments, relay } => {
                                if relay.source.id().is_some()
                                    && self.registry.events.trigger_game(name, &arguments)
                                    && let Some(server) = &self.registry.server_events
                                {
                                    let relay = server.send_timeout(
                                        ServerEvent::RelayGame(relay),
                                        RELAY_TIMEOUT,
                                    );
                                    if relay.await.is_err() {
                                        crate::console::error!(
                                            "A game event was dropped because the network queue stayed full."
                                        );
                                    }
                                }
                            }
                        }
                        self.apply_commands();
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
                        self.apply_commands();
                    } else {
                        http_open = false;
                    }
                }
                reply = self.outbound_replies.recv() => {
                    if let Some(reply) = reply {
                        if let Err(error) = self.registry.outbound_http.complete(reply, &self.registry.events) {
                            crate::console::error!("Outbound script HTTP response could not be delivered: {error:#}");
                        }
                        self.apply_commands();
                    }
                }
                () = self.registry.http.body_ready.notified() => {
                    self.registry.http.poll(Instant::now());
                    self.apply_commands();
                    tokio::task::yield_now().await;
                }
                () = wait_for_world(self.registry.world.as_ref()) => {
                    self.dispatch_world_events();
                    self.apply_commands();
                    tokio::task::yield_now().await;
                }
                () = std::future::ready(()), if self.lifecycle.ticks.borrow().has_requests() => {
                    let requested = self.lifecycle.ticks.borrow_mut().take_requests();
                    let now = Instant::now();
                    for resource in requested {
                        self.lifecycle.tick_resource(&resource, now, &metrics);
                    }
                    self.apply_commands();
                    tokio::task::yield_now().await;
                }
                () = wake.notified() => {
                    let awake = self.lifecycle.ticks.borrow().awake_hosts();
                    let now = Instant::now();
                    for resource in awake {
                        self.lifecycle.tick_resource(&resource, now, &metrics);
                    }
                    self.apply_commands();
                    tokio::task::yield_now().await;
                }
                () = wait_for_tick(deadline) => {
                    let started = Instant::now();
                    if let Some(warning) = hitch.tick(started) {
                        self.registry.admin.server_notice(&warning);
                        self.record_hitch(&warning);
                    }
                    self.tick(&metrics);
                    self.registry.http.poll(Instant::now());
                    self.apply_commands();
                    metrics.observe_loop(crate::metrics::Loop::Main, started.elapsed());
                    let finished = Instant::now();
                    next_tick = finished + TICK;
                    idle_tick = finished + Duration::from_millis(50);
                    tokio::task::yield_now().await;
                }
            }
            if self.registry.events.dispatch_player_renames() {
                self.apply_commands();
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

    pub(super) fn dispatch_world_events(&self) {
        let Some(world) = &self.registry.world else {
            return;
        };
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
                    departing,
                } => {
                    let dispatch = || {
                        self.registry
                            .events
                            .trigger_scope(observer, player, entered)
                    };
                    let result = match departing {
                        Some(ped) => world.with_departing_player(ped, dispatch),
                        None => dispatch(),
                    };
                    if let Err(error) = result {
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
                WorldEvent::PedHealth(change) => {
                    let attacker = (change.damage_source != 0)
                        .then(|| world.entity_for_object(change.damage_source))
                        .flatten()
                        .map_or(0, |entity| i64::from(entity.handle));
                    let weapon = i64::from(change.weapon as u32);
                    let mut events = vec![(
                        b"onPedHealthChanged".as_slice(),
                        vec![
                            i64::from(change.ped),
                            i64::from(change.old_health),
                            i64::from(change.health),
                            i64::from(change.old_armour),
                            i64::from(change.armour),
                            attacker,
                            weapon,
                        ],
                    )];
                    if change.old_health > 0 && change.health <= 0 {
                        events.push((b"onPedDeath", vec![i64::from(change.ped), attacker, weapon]));
                    }
                    for (name, values) in events {
                        if let Err(error) = self
                            .registry
                            .events
                            .trigger_args(name, values.into_iter().map(mlua::Value::Integer))
                        {
                            crate::console::error!(
                                "could not dispatch ped health event: {error:#}"
                            );
                        }
                    }
                }
                WorldEvent::DecoyShot(player, shot) => {
                    if let Err(error) = self.registry.events.trigger_decoy_shot(player, shot) {
                        crate::console::error!("could not dispatch playerShotDecoy: {error:#}");
                    }
                }
                WorldEvent::DecoyFinished(result) => {
                    if result.worth_telling() {
                        crate::console::info!("{}", result.describe());
                    }
                    if let Err(error) = self.registry.events.trigger_decoy_result(&result) {
                        crate::console::error!("could not dispatch playerDecoyResult: {error:#}");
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

    fn run_waiting_commands(&mut self) {
        if !self.waiting.holds_console() && self.registry.admin.begin_frame(Instant::now()) {
            self.run_batches();
        }
    }

    fn console_line(&mut self, line: &str, terminal: bool) {
        let admin = Rc::clone(&self.registry.admin);
        if terminal {
            admin.buffer_console(line);
            self.run_waiting_commands();
            return;
        }
        let held = admin.set_aside();
        admin.buffer_console(line);
        for _ in 0..1024 {
            if self.quit_reason.is_some() || !admin.begin_frame(Instant::now()) {
                break;
            }
            self.run_batches();
        }
        admin.put_back(held);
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
