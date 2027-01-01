mod acl;
mod exec;
mod icon;
mod pools;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    config::{
        ConsoleInput, ConvarMode, PlayersToken, ResourceCommand, SharedStartupState,
        StartupCommand, StartupState, VOICE_ADMIN_PASSWORD, private_convar,
    },
    console::filters,
    server::{ObjectIdCounts, PlayerSnapshot, ScriptWorld, Sessions},
};

use self::acl::{Access, Acl, CONSOLE, EVERYONE};
use super::CSHARP_PERMISSION;
use super::grants::Grants;
use super::lifecycle::ResourceLifecycle;
use super::natives::{convar_listeners::Listeners, references::RetainedReference};

const MAX_NESTING: usize = 32;
const MAX_PENDING: usize = 1024;
const MAX_PLAYER_OUTPUT: usize = 64 * 1024;
const BYPASS_FOW: &str = "bypassFOW";
const BUILTINS: &[(&str, i32)] = &[
    ("+vstr", 2),
    ("-vstr", 2),
    ("add_ace", 3),
    ("add_convar_permission", 3),
    ("add_filesystem_permission", 3),
    ("add_principal", 2),
    ("add_unsafe_child_process_permission", 1),
    ("add_unsafe_csharp_permission", 1),
    ("add_unsafe_worker_permission", 1),
    ("block_net_game_event", 1),
    ("cmdlist", 0),
    ("con_addChannelFilter", 2),
    ("con_channelFilters", 0),
    ("con_removeChannelFilter", 2),
    ("ensure", 1),
    ("exec", 1),
    ("fileserver_add", 2),
    ("fileserver_list", 0),
    ("fileserver_remove", 1),
    ("force_enet_disconnect", 1),
    ("heartbeat", 0),
    ("increase_pool_size", 2),
    ("list_aces", 0),
    ("list_principals", 0),
    ("load_server_icon", 1),
    ("onesync_clearArea", 4),
    ("onesync_showObjectIds", 0),
    ("profiler", 0),
    ("profiler", 1),
    ("profiler", 2),
    ("profiler", 3),
    ("quit", 0),
    ("quit", 1),
    ("refresh", 0),
    ("remove_ace", 3),
    ("remove_principal", 2),
    ("resource_advisories", -1),
    ("restart", 1),
    ("set", 2),
    ("seta", 2),
    ("setr", 2),
    ("sets", 2),
    ("start", 1),
    ("stop", 1),
    ("test_ace", 2),
    ("toggle", 3),
    ("toggle", 1),
    ("unblock_net_game_event", 1),
    ("vstr", 1),
    ("wait", 1),
];
const UNLISTED: &[&str] = &[
    "add_ace",
    "add_convar_permission",
    "add_filesystem_permission",
    "add_principal",
    "add_unsafe_child_process_permission",
    "add_unsafe_worker_permission",
    "con_addChannelFilter",
    "con_channelFilters",
    "con_removeChannelFilter",
    "force_enet_disconnect",
    "list_aces",
    "list_principals",
    "mumble_adminPass",
    "mumble_allowExternalConnections",
    "mumble_disableServer",
    "mumble_logLevel",
    "mumble_maxClientsPerIP",
    "profiler",
    "remove_ace",
    "remove_principal",
    "test_ace",
];

pub(crate) enum CommandRequest {
    Terminal(String),
    Rcon(String, Box<dyn FnOnce(String) + Send + Sync>),
    Player(PlayerSnapshot, String),
}

pub(super) enum Effect {
    Resource(ResourceCommand, Vec<String>),
    Quit(String),
}

#[derive(Clone)]
struct BufferedCommand {
    action: StartupCommand,
    principals: Vec<String>,
    source: u16,
    caller: Option<String>,
}

pub(super) struct HeldCommands {
    resume: Option<Instant>,
    buffer: VecDeque<BufferedCommand>,
}

#[derive(Default)]
struct Capture {
    text: String,
    player: Option<u16>,
}

struct Registered {
    name: String,
    resource: String,
    handler: Rc<RetainedReference>,
}

pub(super) struct Administration {
    state: SharedStartupState,
    sessions: Option<Sessions>,
    world: Option<ScriptWorld>,
    listeners: Rc<Listeners>,
    acl: RefCell<Acl>,
    exec: RefCell<exec::Execution>,
    pools: RefCell<pools::PoolSizes>,
    registered: RefCell<BTreeMap<String, Registered>>,
    contexts: RefCell<Vec<Vec<String>>>,
    starting: Cell<bool>,
    lifecycle: RefCell<Weak<ResourceLifecycle>>,
    grants: RefCell<Grants>,
    effects: RefCell<VecDeque<Effect>>,
    resume: Cell<Option<Instant>>,
    buffer: RefCell<VecDeque<BufferedCommand>>,
    player_output: RefCell<Option<Capture>>,
    pub(super) console: super::natives::console_output::ConsoleOutput,
}

impl Administration {
    pub(super) fn network_sample(&self) -> (usize, Vec<i32>) {
        self.sessions
            .as_ref()
            .map_or_else(Default::default, Sessions::network_sample)
    }

    pub(super) fn new(
        state: SharedStartupState,
        sessions: Option<Sessions>,
        world: Option<ScriptWorld>,
        listeners: Rc<Listeners>,
        grants: Grants,
    ) -> Self {
        let mut acl = Acl::default();
        acl.entry(CONSOLE, "command", Access::Allow, true);
        Self {
            state,
            sessions,
            world,
            listeners,
            acl: RefCell::new(acl),
            exec: RefCell::default(),
            pools: RefCell::default(),
            registered: RefCell::default(),
            contexts: RefCell::default(),
            starting: Cell::new(true),
            lifecycle: RefCell::default(),
            grants: RefCell::new(grants),
            effects: RefCell::default(),
            resume: Cell::default(),
            buffer: RefCell::default(),
            player_output: RefCell::default(),
            console: super::natives::console_output::ConsoleOutput::default(),
        }
    }

    pub(super) fn handles(&self, name: &str) -> bool {
        BUILTINS
            .iter()
            .any(|&(builtin, _)| builtin.eq_ignore_ascii_case(name))
            || self.registered.borrow().contains_key(name)
    }

    pub(super) fn register(
        &self,
        resource: &str,
        name: &str,
        restricted: bool,
        handler: RetainedReference,
    ) {
        let handler = Rc::new(handler);
        let key = name.to_ascii_lowercase();
        if key.is_empty()
            || BUILTINS
                .iter()
                .any(|&(builtin, _)| builtin.eq_ignore_ascii_case(&key))
        {
            return;
        }

        let mut registered = self.registered.borrow_mut();
        if let Some(command) = registered.get_mut(&key) {
            if command.name == name {
                command.handler = handler;
            }
            return;
        }

        let object = format!("command.{key}");
        let mut acl = self.acl.borrow_mut();
        acl.entry(
            &format!("resource.{resource}"),
            &object,
            Access::Allow,
            true,
        );
        if !restricted {
            acl.entry(EVERYONE, &object, Access::Allow, true);
        }
        registered.insert(
            key,
            Registered {
                name: name.to_owned(),
                resource: resource.to_owned(),
                handler,
            },
        );
    }

    pub(super) fn unregister(&self, resource: &str) {
        self.console.remove_resource(resource);
        let mut acl = self.acl.borrow_mut();
        let owner = format!("resource.{resource}");
        self.registered.borrow_mut().retain(|key, entry| {
            if entry.resource != resource {
                return true;
            }
            let object = format!("command.{key}");
            acl.entry(&owner, &object, Access::Allow, false);
            acl.entry(EVERYONE, &object, Access::Allow, false);
            false
        });
    }

    pub(super) fn enumerate(&self, lua: &Lua, resource: Option<&str>) -> mlua::Result<Table> {
        let mut entries: Vec<(Cow<'static, str>, Option<String>, i32)> = Vec::new();
        if resource.is_none() {
            entries.extend(
                BUILTINS
                    .iter()
                    .filter(|(name, _)| !UNLISTED.contains(name))
                    .map(|&(name, arity)| (name.into(), None, arity)),
            );
            let state = StartupState::read(&self.state);
            let settings = state.named_convars().map(|(name, _)| name);
            for name in settings.filter(|name| !UNLISTED.contains(&name.as_str())) {
                entries.extend([0, 1].map(|arity| (name.clone().into(), None, arity)));
            }
        }
        entries.extend(
            self.registered
                .borrow()
                .values()
                .filter(|command| resource.is_none_or(|resource| command.resource == resource))
                .map(|command| {
                    let resource = Some(command.resource.clone());
                    (command.name.clone().into(), resource, -1)
                }),
        );
        entries.sort_by(|(left, ..), (right, ..)| {
            let left = left.bytes().map(|byte| byte.to_ascii_lowercase());
            left.cmp(right.bytes().map(|byte| byte.to_ascii_lowercase()))
        });
        let name_key = lua.create_string("name")?;
        let resource_key = lua.create_string("resource")?;
        let arity_key = lua.create_string("arity")?;
        let internal = lua.create_string("internal")?;
        let list = lua.create_table_with_capacity(entries.len(), 0)?;
        for (index, (name, resource, arity)) in entries.into_iter().enumerate() {
            let entry = lua.create_table_with_capacity(0, 3)?;
            entry.raw_set(&name_key, &*name)?;
            match resource {
                Some(resource) => entry.raw_set(&resource_key, resource)?,
                None => entry.raw_set(&resource_key, &internal)?,
            }
            entry.raw_set(&arity_key, arity)?;
            list.raw_set(index + 1, entry)?;
        }
        Ok(list)
    }

    pub(super) fn principal_allowed(&self, principal: &str, object: &str) -> bool {
        self.acl.borrow().allowed(principal, object)
    }

    fn player_principals(&self, id: u32) -> Option<Vec<String>> {
        let identifiers = self.sessions.as_ref()?.player_identifiers(id)?;
        Some(player_principals(id, &identifiers))
    }

    pub(super) fn player_allowed(&self, id: u32, object: &str) -> bool {
        self.player_principals(id)
            .is_some_and(|principals| self.allowed(&principals, object))
    }

    pub(super) fn refresh_fog_bypass(&self, observer: Option<u16>) {
        if let Some(world) = &self.world {
            world.refresh_fog_bypass(observer, |id| {
                self.player_allowed(u32::from(id), BYPASS_FOW)
            });
        }
    }

    pub(super) fn current_allowed(&self, object: &str) -> bool {
        let contexts = self.contexts.borrow();
        self.allowed(contexts.last().map_or(&[], Vec::as_slice), object)
    }

    fn allowed(&self, principals: &[String], object: &str) -> bool {
        let acl = self.acl.borrow();
        if principals.is_empty() {
            return acl.allowed(EVERYONE, object);
        }
        principals
            .iter()
            .any(|principal| acl.allowed(principal, object))
    }

    #[cfg(test)]
    pub(super) fn terminal(&self, input: ConsoleInput) {
        self.run(input, vec![CONSOLE.to_owned()], 0, None);
    }

    fn run(&self, input: ConsoleInput, principals: Vec<String>, source: u16, caller: Option<&str>) {
        let depth = self.exec.borrow().batches.len();
        self.dispatch(input, principals, source, caller);
        self.run_down_to(depth);
    }

    fn append(
        &self,
        actions: impl IntoIterator<Item = StartupCommand>,
        principals: &[String],
        source: u16,
        caller: Option<&str>,
    ) {
        let mut buffer = self.buffer.borrow_mut();
        for action in actions {
            if buffer.len() >= exec::COMMANDS {
                drop(buffer);
                self.diagnostic("Pending console command limit exceeded.\n");
                return;
            }
            buffer.push_back(BufferedCommand {
                action,
                principals: principals.to_vec(),
                source,
                caller: caller.map(str::to_owned),
            });
        }
    }

    pub(super) fn buffer_console(&self, line: &str) {
        let inputs = ConsoleInput::line(line).map(StartupCommand::Console);
        self.append(inputs, &[CONSOLE.to_owned()], 0, None);
    }

    pub(super) fn set_aside(&self) -> HeldCommands {
        HeldCommands {
            resume: self.resume.take(),
            buffer: self.buffer.take(),
        }
    }

    pub(super) fn put_back(&self, held: HeldCommands) {
        self.resume.set(held.resume.or(self.resume.get()));
        let added = self.buffer.replace(held.buffer);
        self.buffer.borrow_mut().extend(added);
    }

    pub(super) fn next_command(&self) -> Option<Instant> {
        self.resume.get().or_else(|| {
            let waiting = !self.buffer.borrow().is_empty();
            waiting.then(|| Instant::now() + Duration::from_millis(1))
        })
    }

    fn integer(&self, value: &str) -> Option<i32> {
        let number = crate::config::console_decimal(value.as_bytes());
        if number.is_none() {
            self.diagnostic(&format!("Could not convert argument 0 ({value}) to int\n"));
        }
        number
    }

    fn wait_time(&self, value: &str) -> Option<Duration> {
        self.integer(value)
            .map(|time| Duration::from_millis(time.max(0) as u64))
    }

    fn list_commands(&self) {
        let mut lines: Vec<_> = BUILTINS
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .chain(
                self.registered
                    .borrow()
                    .values()
                    .map(|command| command.name.clone()),
            )
            .collect();
        let state = StartupState::read(&self.state);
        lines.extend(state.named_convars().map(|(name, value)| {
            if private_convar(&name) || !state.can_read_convar(None, name.as_bytes()) {
                return format!("{name} = <hidden>");
            }
            format!("{name} = {value}")
        }));
        drop(state);
        lines.sort_by_cached_key(|line| line.to_ascii_lowercase());
        lines.dedup();
        for line in lines {
            let line = format!("{line}\n");
            if !self.capture_print("CmdSystem", &line) {
                let _ = crate::console::write("CmdSystem", line.as_bytes(), false);
            }
        }
    }

    pub(super) fn capture_console(&self, run: impl FnOnce()) -> String {
        self.capture(None, run)
    }

    fn capture(&self, player: Option<u16>, run: impl FnOnce()) -> String {
        let capture = Capture {
            text: String::new(),
            player,
        };
        let previous = self.player_output.replace(Some(capture));
        run();
        self.player_output
            .replace(previous)
            .unwrap_or_default()
            .text
    }

    pub(super) fn player(&self, player: &PlayerSnapshot, line: &str) -> Option<String> {
        if let Some((id, identifiers)) = self
            .sessions
            .as_ref()
            .and_then(|sessions| sessions.command_principals(player))
            && let Some(input) = ConsoleInput::single(line)
        {
            let output = self.capture(Some(id), || {
                self.run(
                    input,
                    player_principals(u32::from(id), &identifiers),
                    id,
                    None,
                );
            });
            return (!output.is_empty()).then_some(output);
        }
        None
    }

    pub(super) fn capturing_print(&self) -> bool {
        self.player_output.borrow().is_some()
    }

    pub(super) fn capture_print(&self, channel: &str, text: &str) -> bool {
        let player = {
            let mut capture = self.player_output.borrow_mut();
            let Some(output) = capture.as_mut() else {
                return false;
            };
            let limit = (MAX_PLAYER_OUTPUT - output.text.len()).min(text.len());
            output
                .text
                .push_str(&text[..text.floor_char_boundary(limit)]);
            output.player
        };
        if let Some(player) = player {
            let channel = format!("forward:{player}/{channel}");
            let _ = crate::console::write(&channel, text.as_bytes(), false);
            self.console.record(&channel, text.as_bytes());
        }
        true
    }

    pub(super) fn print(&self, channel: &str, text: &str) {
        if let Some(resource) = channel.strip_prefix("script:") {
            crate::structured_trace::script_log(resource, text.as_bytes());
        }
        if self.capture_print(channel, text) {
            return;
        }
        for line in text.lines() {
            match channel.strip_prefix("script:") {
                Some(resource) => crate::console::script(resource, line),
                None => crate::console::line(channel, format_args!("{line}"), false),
            }
        }
        self.console.record(channel, text.as_bytes());
    }

    pub(super) fn server_notice(&self, text: &str) {
        let _ = crate::console::write(crate::console::SERVER, text.as_bytes(), false);
        self.console.record("trace", text.as_bytes());
    }

    fn console_output(&self, text: &str) {
        if !self.capture_print("cmd", text) {
            let _ = crate::console::write("cmd", text.as_bytes(), false);
        }
    }

    fn diagnostic(&self, text: &str) {
        if !self.capture_print("cmd", text) {
            let _ = crate::console::write("cmd", text.as_bytes(), true);
            self.console.record("cmd", text.as_bytes());
        }
    }

    fn object_id_dump(&self) {
        let (global, clients) = self
            .world
            .as_ref()
            .map(ScriptWorld::object_id_counts)
            .unwrap_or_default();
        let mut lines = vec![format!("^2GLOBAL: {}^7\n", object_id_summary(&global))];
        if let Some(sessions) = &self.sessions {
            for (id, name) in sessions.object_id_clients() {
                let summary = object_id_summary(
                    id.and_then(|id| clients.get(&id))
                        .unwrap_or(&ObjectIdCounts::default()),
                );
                lines.push(format!("{name}^7: {summary}\n"));
            }
        }
        lines.push("---------------- END OBJECT ID DUMP ----------------\n".to_owned());
        for line in lines {
            if !self.capture_print("net", &line) {
                let _ = crate::console::write("net", line.as_bytes(), false);
                self.console.record("net", line.as_bytes());
            }
        }
    }

    pub(super) fn attach(&self, lifecycle: Weak<ResourceLifecycle>) {
        self.lifecycle.replace(lifecycle);
    }

    pub(super) fn finish_startup(&self) {
        self.starting.set(false);
    }

    pub(super) fn grants(&self) -> std::cell::Ref<'_, Grants> {
        self.grants.borrow()
    }

    pub(super) fn grant(&self, command: &str, arguments: &[&str]) {
        self.grants.borrow_mut().add(command, arguments);
    }

    pub(super) fn run_as<T>(&self, principals: Vec<String>, action: impl FnOnce() -> T) -> T {
        self.contexts.borrow_mut().push(principals);
        let result = action();
        self.contexts.borrow_mut().pop();
        result
    }

    pub(super) fn execute(&self, resource: &str, raw: &str) {
        let mut principals = self.contexts.borrow().last().cloned().unwrap_or_default();
        if let Some(input) = ConsoleInput::single(raw) {
            let owner = format!("resource.{resource}");
            principals.push(owner);
            self.run(input, principals, 0, Some(resource));
        }
    }

    pub(super) fn take_effect(&self) -> Option<Effect> {
        self.effects.borrow_mut().pop_front()
    }

    pub(super) fn update_convar(
        &self,
        caller: Option<&str>,
        name: &str,
        value: &str,
        mode: ConvarMode,
    ) {
        let name = {
            let mut state = StartupState::write(&self.state);
            state
                .update_convar(name.as_bytes(), value.as_bytes(), mode)
                .filter(|name| state.can_read_convar(caller, name))
        };
        if let Some(name) = name {
            if name.eq_ignore_ascii_case(b"developer") {
                filters::set_developer(crate::config::console_decimal(value.as_bytes()) > Some(0));
            }
            self.listeners.notify(&name);
        }
    }

    fn readable_convar(&self, caller: Option<&str>, name: &str) -> Option<String> {
        let state = StartupState::read(&self.state);
        (!private_convar(name)
            && state.convar(name.as_bytes()).is_some()
            && state.can_read_convar(caller, name.as_bytes()))
        .then(|| state.text_convar(name))
    }

    fn dispatch(
        &self,
        input: ConsoleInput,
        principals: Vec<String>,
        source: u16,
        caller: Option<&str>,
    ) {
        if self.contexts.borrow().len() >= MAX_NESTING {
            crate::console::error!("Console command nesting limit exceeded.");
            return;
        }
        if matches!(
            input.name.as_str(),
            "txaevent" | "txainitialdata" | "txareportresources" | "txasetdebugmode"
        ) && (source != 0 || caller.is_some())
        {
            return;
        }
        if private_convar(&input.name) {
            return;
        }

        let args: Vec<_> = input.args.iter().map(String::as_str).collect();
        let ConsoleInput {
            name, typed, raw, ..
        } = &input;
        let mut arities = BUILTINS
            .iter()
            .filter(|&&(builtin, _)| builtin.eq_ignore_ascii_case(name));
        let builtin = arities.clone().next().is_some();
        let handler = self
            .registered
            .borrow()
            .get(name)
            .map(|command| Rc::clone(&command.handler));
        let convar = StartupState::read(&self.state)
            .convar(name.as_bytes())
            .is_some();
        if !builtin && handler.is_none() && !convar {
            if !self.handled_by_script(&input, principals, source) && source == 0 {
                self.diagnostic(&format!("No such command {typed}.\n"));
            }
            return;
        }
        if !self.allowed(&principals, &format!("command.{name}")) {
            self.diagnostic(&format!("Access denied for command {name}.\n"));
            return;
        }
        if let Some(&(_, wanted)) = arities.clone().next()
            && !arities
                .any(|&(_, arity)| arity == -1 || usize::try_from(arity).ok() == Some(args.len()))
        {
            self.diagnostic(&format!(
                "Argument count mismatch (passed {}, wanted {wanted})\n",
                args.len()
            ));
            return;
        }
        if let Some(handler) = handler {
            self.run_as(principals, || {
                self.run_handler(name, source, &input.args, raw, &handler);
            });
            return;
        }

        if ResourceCommand::argument_count(name).is_some() {
            let command = ResourceCommand::from_args(name, &args);
            let ready = caller.is_some() && self.effects.borrow().is_empty();
            let lifecycle = self.lifecycle.borrow().upgrade();
            if ready
                && let Some(lifecycle) = lifecycle
                && self.run_as(principals.clone(), || lifecycle.run_from_script(&command))
            {
                return;
            }
            self.queue(Effect::Resource(command, principals));
            return;
        }
        let verb = if name == "seta" { "set" } else { name.as_str() };
        match (verb, args.as_slice()) {
            ("exec", [path]) => self.execute_config(path, &principals, source, caller),
            ("block_net_game_event" | "unblock_net_game_event", [event]) => {
                let blocked = name == "block_net_game_event";
                if event.is_empty() {
                    let action = if blocked { "block" } else { "unblock" };
                    self.diagnostic(&format!("You must specify an event name to {action}.\n"));
                } else {
                    StartupState::write(&self.state).set_game_event_blocked(event, blocked);
                }
            }
            ("onesync_cleararea", [_, _, _, _]) => {
                let mut bounds = [0.0; 4];
                for (index, (coordinate, input)) in bounds.iter_mut().zip(args).enumerate() {
                    let Some(value) = super::natives::convars::parse_float(input.as_bytes()) else {
                        self.diagnostic(&format!(
                            "Could not convert argument {index} ({input}) to float\n"
                        ));
                        return;
                    };
                    *coordinate = value;
                }
                if let Some(world) = &self.world {
                    world.clear_area(bounds);
                }
            }
            ("cmdlist", []) => self.list_commands(),
            ("resource_advisories", arguments) => {
                let lifecycle = self.lifecycle.borrow().upgrade();
                if let Some(lifecycle) = lifecycle {
                    lifecycle.advisory_command(arguments.first().copied());
                }
            }
            ("con_addchannelfilter", [pattern, action]) => filters::add(pattern, action),
            ("con_removechannelfilter", [pattern, action]) => filters::remove(pattern, action),
            ("con_channelfilters", []) => {
                for line in filters::list() {
                    self.console_output(&line);
                }
            }
            ("force_enet_disconnect", [player]) => {
                let Some(player) = self.integer(player) else {
                    return;
                };
                if let Some(lifecycle) = self.lifecycle.borrow().upgrade()
                    && let Ok(player) = u16::try_from(player)
                {
                    lifecycle.disconnect(player);
                }
            }
            ("wait", [time]) => {
                if let Some(time) = self.wait_time(time) {
                    self.resume.set(Some(Instant::now() + time));
                }
            }
            ("onesync_showobjectids", []) => self.object_id_dump(),
            ("profiler", arguments) => {
                let report = {
                    let mut state = StartupState::write(&self.state);
                    let root = state.server_root.clone();
                    state.profiler.command(arguments, &root)
                };
                if !self.capture_print("cmd", &report) {
                    let _ = crate::console::write("cmd", report.as_bytes(), false);
                }
            }
            ("fileserver_add", [pattern, url]) => {
                if let Err(error) = StartupState::write(&self.state)
                    .file_servers
                    .add(pattern, url)
                {
                    self.diagnostic(&format!(
                        "Invalid file server pattern {pattern:?}: {error}\n"
                    ));
                }
            }
            ("fileserver_remove", [pattern]) => {
                StartupState::write(&self.state)
                    .file_servers
                    .remove(pattern);
            }
            ("load_server_icon", [path]) => {
                let root = StartupState::read(&self.state).server_root.clone();
                match icon::load(&root, path) {
                    Ok(encoded) => StartupState::write(&self.state).publish_server_icon(encoded),
                    Err(message) => self.diagnostic(&message),
                }
            }
            ("fileserver_list", []) => {
                let state = StartupState::read(&self.state);
                for (pattern, url) in state.file_servers.entries() {
                    let line = format!("{pattern} -> {url}\n");
                    if !self.capture_print("cmd", &line) {
                        let _ = crate::console::write("cmd", line.as_bytes(), false);
                    }
                }
            }
            ("increase_pool_size", [pool, amount]) => self.increase_pool_size(pool, amount, caller),
            ("heartbeat", []) => {
                StartupState::read(&self.state)
                    .listing_refresh
                    .send_replace(());
            }
            ("quit", [] | [""]) => self.queue(Effect::Quit("Quit command executed.".to_owned())),
            ("quit", [reason]) => self.queue(Effect::Quit((*reason).to_owned())),
            ("add_ace" | "remove_ace", [principal, object, access]) => {
                let Some(access) = Access::parse(access) else {
                    crate::console::error!("Access type needs to be 'allow' or 'deny'.");
                    return;
                };
                if principals
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(principal))
                {
                    crate::console::error!("Changing ones own access is not permitted.");
                    return;
                }
                self.acl
                    .borrow_mut()
                    .entry(principal, object, access, name == "add_ace");
                if object.eq_ignore_ascii_case(BYPASS_FOW) {
                    self.refresh_fog_bypass(None);
                }
            }
            ("add_principal" | "remove_principal", [child, parent]) => {
                self.acl
                    .borrow_mut()
                    .inherit(child, parent, name == "add_principal");
                self.refresh_fog_bypass(None);
            }
            ("test_ace", [principal, object]) => {
                self.console_output(&format!(
                    "{principal} -> {object} = {}\n",
                    self.principal_allowed(principal, object)
                ));
            }
            ("list_aces", []) => self
                .acl
                .borrow()
                .list_entries(|line| self.console_output(line)),
            ("list_principals", []) => self
                .acl
                .borrow()
                .list_principals(|line| self.console_output(line)),
            (
                "add_filesystem_permission"
                | "add_unsafe_child_process_permission"
                | "add_unsafe_csharp_permission"
                | "add_unsafe_worker_permission",
                arguments,
            ) => {
                let from_script = caller.is_some();
                if self.starting.get() && !(from_script && name == CSHARP_PERMISSION) {
                    self.grant(name, arguments);
                    return;
                }
                self.diagnostic(&if from_script && name == CSHARP_PERMISSION {
                    format!("{name} works only in server.cfg.\n")
                } else {
                    format!("{name} is only executable before the server finished execution.\n")
                });
            }
            ("add_convar_permission", [resource, operation, variable]) => {
                if *operation == "read" && !private_convar(variable) {
                    StartupState::write(&self.state)
                        .grant_convar_read(resource, variable.as_bytes());
                }
            }
            ("set" | "setr" | "sets", [variable, value]) => {
                if let Some(field) = crate::metrics::Credentials::field(variable) {
                    if verb == "set" && source == 0 && caller.is_none() {
                        let update = crate::metrics::CredentialUpdate::new(field, value);
                        StartupState::write(&self.state)
                            .perf_credentials
                            .update(&update);
                    }
                    return;
                }
                if verb == "set" && variable.eq_ignore_ascii_case("rcon_password") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state).rcon_password = PlayersToken::new(value);
                    }
                    return;
                }
                if verb == "set" && variable.eq_ignore_ascii_case(VOICE_ADMIN_PASSWORD) {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state).voice_admin_password =
                            PlayersToken::new(value);
                    }
                    return;
                }
                if verb == "set" && variable.eq_ignore_ascii_case("sv_playersToken") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state)
                            .set_players_token(PlayersToken::new(value));
                    }
                    return;
                }
                if verb == "set" && variable.eq_ignore_ascii_case("sv_profileDataToken") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state)
                            .set_profile_token(PlayersToken::new(value));
                    }
                    return;
                }
                let mode = match verb {
                    "setr" => ConvarMode::Replicated,
                    "sets" => ConvarMode::ServerInfo,
                    _ => ConvarMode::Plain,
                };
                self.update_convar(caller, variable, value, mode);
            }
            ("toggle", [variable, values @ ..]) => {
                let (first, second) = match values {
                    [first, second] => (*first, *second),
                    _ => ("1", "0"),
                };
                if let Some(value) = self.readable_convar(caller, variable) {
                    let value = match value.as_str() {
                        "true" => "1",
                        "false" => "0",
                        value => value,
                    };
                    let next = if value == first { second } else { first };
                    self.update_convar(caller, variable, next, ConvarMode::Plain);
                }
            }
            ("vstr" | "+vstr", [variable, ..]) | ("-vstr", [_, variable]) => {
                if let Some(commands) = self.readable_convar(caller, variable) {
                    let inputs = ConsoleInput::line(&commands).map(StartupCommand::Console);
                    self.append(inputs, &principals, source, caller);
                }
            }
            (_, [_]) if convar && StartupState::read(&self.state).read_only(name.as_bytes()) => {
                self.diagnostic(&format!(
                    "Warning: '{name}' is read only. Try using `+set` in the command line, or prefixing the command with `set` in the server startup script.\n"
                ));
            }
            (_, [value]) if convar => {
                self.update_convar(caller, name, value, ConvarMode::Plain);
            }
            (_, []) if convar => {
                let line = {
                    let state = StartupState::read(&self.state);
                    let value = state.text_convar(name);
                    format!("\"{}\" is \"{value}\"\n", state.display_name(name))
                };
                self.console_output(&line);
            }
            _ => {}
        }
    }

    fn handled_by_script(
        &self,
        input: &ConsoleInput,
        principals: Vec<String>,
        source: u16,
    ) -> bool {
        let Some(lifecycle) = self.lifecycle.borrow().upgrade() else {
            return false;
        };
        let events = lifecycle.events();
        let allowed = self.allowed(&principals, &format!("command.{}", input.name));
        self.run_as(principals, || {
            (allowed && events.trigger_rcon_command(&input.typed, &input.args))
                || (source != 0 && events.trigger_command_fallback(&input.raw, source))
        })
    }

    fn queue(&self, effect: Effect) {
        let mut effects = self.effects.borrow_mut();
        if effects.len() == MAX_PENDING {
            crate::console::error!("Pending console command limit exceeded.");
        } else {
            effects.push_back(effect);
        }
    }

    fn run_handler(
        &self,
        name: &str,
        source: u16,
        args: &[String],
        raw: &str,
        handler: &RetainedReference,
    ) {
        let Some(lua) = handler.lua() else {
            return;
        };
        let result = (|| {
            let args = lua.create_sequence_from(args.iter().map(String::as_str))?;
            handler.notify(MultiValue::from_vec(vec![
                Value::Integer(i64::from(source)),
                Value::Table(args),
                Value::String(lua.create_string(raw)?),
            ]))
        })();
        if let Err(error) = result {
            crate::console::error!("Could not execute command {name:?}: {error:#}");
        }
    }
}

fn player_principals(id: u32, identifiers: &[String]) -> Vec<String> {
    identifiers
        .iter()
        .map(|value| format!("identifier.{value}"))
        .chain(std::iter::once(format!("player.{id}")))
        .collect()
}

fn object_id_summary(counts: &ObjectIdCounts) -> String {
    let ObjectIdCounts { used, sent } = *counts;
    let percent = if sent == 0 && used == 0 {
        "-nan".to_owned()
    } else {
        format!("{:.2}", (used as f32 / sent as f32) * 100.0)
    };
    format!("{used}/{sent} object IDs used/sent ({percent} percent)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ServerConfig, server::SpawnKind};

    #[test]
    fn registered_commands_are_listed_by_name_without_case() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let resource = directory.path().join("probe");
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 's.lua'",
        )?;
        std::fs::write(
            resource.join("s.lua"),
            r#"
RegisterCommand('Zeta', function() end)
RegisterCommand('alpha', function() end)
local own = GetResourceCommands(GetCurrentResourceName())
assert(#own == 2 and own[1].name == 'alpha' and own[2].name == 'Zeta')
assert(own[1].resource == 'probe' and own[1].arity == -1)
local all, previous, internal = GetRegisteredCommands(), '', 0
for _, command in ipairs(all) do
    assert(previous <= command.name:lower(), command.name)
    previous = command.name:lower()
    if command.resource == 'internal' then internal = internal + 1 end
end
assert(internal == #all - 2 and internal > 20)
listed = true
"#,
        )?;
        let mut config = ServerConfig::default();
        config.start_resources.push("probe".into());
        let catalog = crate::resources::ResourceCatalog::discover(directory.path())?;
        let runtime = crate::scripting::ScriptRuntime::start(&catalog, &config)?;
        let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
        assert!(globals.get::<bool>("listed")?);
        Ok(())
    }

    #[test]
    fn seta_and_cmdlist_keep_secrets_hidden_and_read_only_settings_stay() {
        let state = StartupState::new(&ServerConfig::default());
        StartupState::write(&state).finish_configuration();
        let admin = Administration::new(
            state.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
        );
        let run =
            |line| admin.capture_console(|| admin.terminal(ConsoleInput::single(line).unwrap()));
        run("seta shown 5");
        run("seta rcon_password secret-value");
        run("set mumble_adminPass secret-value");
        assert!(
            StartupState::read(&state)
                .rcon_password
                .matches("secret-value")
        );
        let list = run("cmdlist");
        assert!(list.contains("\nshown = 5\n"), "{list}");
        assert!(list.contains("\nrcon_password = <hidden>\n"), "{list}");
        assert!(list.contains("\nmumble_adminPass = <hidden>\n"), "{list}");
        assert!(list.contains("\nwait\n") && !list.contains("secret-value"));
        run("set sv_enforceGameBuild 2699");
        run("sv_enforceGameBuild 2699");
        assert_eq!(
            StartupState::read(&state).text_convar("sv_enforceGameBuild"),
            "3889"
        );
    }

    #[test]
    fn commands_share_one_buffer_that_stops_at_each_wait() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        for (name, text) in [
            ("w1", "log w1a\nwait 60000\nlog w1b"),
            ("w2", "log w2a\nexec w1.cfg\nlog w2b"),
            ("v3", "log v3a\nvstr vs\nlog v3b"),
        ] {
            std::fs::write(temp.path().join(format!("{name}.cfg")), text)?;
        }
        let state = StartupState::new(&ServerConfig::default());
        StartupState::write(&state).server_root = temp.path().to_owned();
        let admin = Administration::new(state, None, None, Rc::default(), Default::default());
        let references = Rc::default();
        let lua = crate::scripting::test_vm_for("probe", 1, &references, &Rc::default())?;
        let log = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&log);
        let record = lua.create_function(move |_, (_, args): (Value, Vec<String>)| {
            seen.borrow_mut().push(args.concat());
            Ok(())
        })?;
        let record = references
            .retain_value(&lua, &Value::Function(record))?
            .expect("function reference");
        admin.register("probe", "log", true, record);
        admin.terminal(ConsoleInput::single("set vs \"log v1;log v2\"").unwrap());
        let run = |line: &str| {
            let mut now = Instant::now();
            admin.buffer_console(line);
            while admin.next_command().is_some() {
                if admin.begin_frame(now) {
                    while admin.step() {}
                } else {
                    log.borrow_mut().push("|".into());
                    now += Duration::from_secs(120);
                }
            }
            log.take().join(" ")
        };
        for (line, expected) in [
            ("log a;wait 60000;log b;log c", "a | b c"),
            ("vstr vs;log b", "b v1 v2"),
            ("exec v3.cfg;log b", "v3a v3b b v1 v2"),
            ("exec w1.cfg;log b", "w1a b | w1b"),
            ("exec w2.cfg;log b", "w2a w1a w2b b | w1b"),
            (
                "log a;exec v3.cfg;log b;wait 60000;log c",
                "a c v3a v3b b | v1 v2",
            ),
        ] {
            assert_eq!(run(line), expected, "{line}");
        }
        assert_eq!(
            admin.capture_console(|| admin.terminal(ConsoleInput::single("wait x").unwrap())),
            "Could not convert argument 0 (x) to int\n"
        );
        assert!(admin.next_command().is_none());
        Ok(())
    }

    #[test]
    fn console_dispatches_both_onesync_commands_and_validates_rectangle_arguments() {
        let world = ScriptWorld::default();
        world
            .spawn(
                1,
                SpawnKind::Object { dynamic: true },
                [1.0, 2.0, 0.0, 0.0],
                0,
            )
            .unwrap();
        let admin = Administration::new(
            StartupState::new(&ServerConfig::default()),
            None,
            Some(world),
            Rc::default(),
            Default::default(),
        );
        let run = |command| {
            admin.player_output.replace(Some(Capture::default()));
            admin.terminal(ConsoleInput::single(command).unwrap());
            admin.player_output.take().unwrap().text
        };
        assert_eq!(
            run("onesync_showObjectIds"),
            "^2GLOBAL: 1/1 object IDs used/sent (100.00 percent)^7\n---------------- END OBJECT ID DUMP ----------------\n"
        );
        assert_eq!(
            run("onesync_clearArea 1 2 3"),
            "Argument count mismatch (passed 3, wanted 4)\n"
        );
        assert_eq!(
            run("onesync_clearArea 1 unwanted 3 4"),
            "Could not convert argument 1 (unwanted) to float\n"
        );
        assert_eq!(run("ONESYNC_CLEARAREA 1 2 3 4"), "");
    }

    #[test]
    fn toggle_and_vstr_follow_stock_and_keep_private_values_out_of_the_console() {
        let state = StartupState::new(&ServerConfig::default());
        let admin =
            Administration::new(state.clone(), None, None, Rc::default(), Default::default());
        let run = |command| {
            admin.player_output.replace(Some(Capture::default()));
            admin.terminal(ConsoleInput::single(command).unwrap());
            let mut limit = 0;
            while limit < 64 {
                if !admin.begin_frame(Instant::now()) {
                    break;
                }
                while admin.step() {}
                limit += 1;
            }
            (admin.player_output.take().unwrap().text, limit)
        };
        let value = |name: &str| StartupState::read(&state).text_convar(name);
        run("set flag true");
        for expected in ["0", "1", "0"] {
            run("TOGGLE flag");
            assert_eq!(value("flag"), expected);
        }
        for expected in ["a", "b", "a"] {
            run("toggle flag a b");
            assert_eq!(value("flag"), expected);
        }
        let version = value("version");
        assert!(version.starts_with("FXServer-master SERVER v1.0.0.38781 "));
        for command in [
            "set VERSION 1",
            "sets version 1",
            "setr version 1",
            "version 1",
            "toggle version",
        ] {
            run(command);
            assert_eq!(value("version"), version);
        }
        run("toggle absent");
        assert!(StartupState::read(&state).convar(b"absent").is_none());
        assert_eq!(
            run("toggle flag a").0,
            "Argument count mismatch (passed 2, wanted 3)\n"
        );

        run("set down \"set first 1; set second 2\"");
        run("set up \"vstr nested\"");
        run("set nested \"set third 3\"");
        run("+vstr down up");
        assert_eq!((value("first"), value("second")), ("1".into(), "2".into()));
        assert_eq!(value("third"), "");
        run("-vstr down up");
        assert_eq!(value("third"), "3");
        run("set loop \"vstr loop\"");
        assert_eq!(run("vstr loop").1, 64);
        admin.set_aside();

        state
            .write()
            .unwrap()
            .set_convar(b"sv_licenseKey", b"set leaked 1");
        run("vstr sv_licenseKey");
        run("toggle sv_licenseKey");
        assert_eq!(value("leaked"), "");
        assert_eq!(value("sv_licenseKey"), "set leaked 1");
    }
}
