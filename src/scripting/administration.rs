mod acl;
mod icon;
mod pools;

use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

use mlua::{Error, Function, Lua, MultiValue, Table, Value};

use crate::{
    config::{
        ConsoleInput, ConvarMode, PlayersToken, ResourceCommand, SharedStartupState, StartupState,
        private_convar,
    },
    server::{ObjectIdCounts, PlayerSnapshot, ScriptWorld, Sessions},
};

use self::acl::{Access, Acl, CONSOLE, EVERYONE};
use super::natives::{
    console_output::terminal_text, convar_listeners::Listeners, references::References,
};

const MAX_NESTING: usize = 32;
const MAX_PENDING: usize = 1024;
const MAX_PLAYER_OUTPUT: usize = 64 * 1024;
const BUILTINS: &[(&str, i32)] = &[
    ("add_ace", 3),
    ("add_convar_permission", 3),
    ("add_filesystem_permission", 3),
    ("add_principal", 2),
    ("block_net_game_event", 1),
    ("ensure", 1),
    ("fileserver_add", 2),
    ("fileserver_list", 0),
    ("fileserver_remove", 1),
    ("heartbeat", 0),
    ("increase_pool_size", 2),
    ("list_aces", 0),
    ("list_principals", 0),
    ("load_server_icon", 1),
    ("onesync_clearArea", 4),
    ("onesync_showObjectIds", 0),
    ("profiler", 1),
    ("profiler", 2),
    ("quit", 0),
    ("quit", 1),
    ("refresh", 0),
    ("remove_ace", 3),
    ("remove_principal", 2),
    ("restart", 1),
    ("set", 2),
    ("setr", 2),
    ("sets", 2),
    ("start", 1),
    ("stop", 1),
    ("test_ace", 2),
    ("unblock_net_game_event", 1),
];

pub(crate) enum CommandRequest {
    #[cfg(windows)]
    Fxdk(crate::server::fxdk::Control),
    Terminal(String),
    Rcon(String, Box<dyn FnOnce(String) + Send + Sync>),
    Player(PlayerSnapshot, String),
}

pub(super) enum Effect {
    Resource(ResourceCommand),
    Quit(String),
}

struct Registered {
    name: String,
    resource: String,
    unrestricted: bool,
    handler: Function,
}

pub(super) struct Administration {
    state: SharedStartupState,
    sessions: Option<Sessions>,
    world: Option<ScriptWorld>,
    references: Rc<References>,
    listeners: Rc<Listeners>,
    acl: RefCell<Acl>,
    pools: RefCell<pools::PoolSizes>,
    registered: RefCell<BTreeMap<String, Registered>>,
    contexts: RefCell<Vec<Vec<String>>>,
    effects: RefCell<VecDeque<Effect>>,
    player_output: RefCell<Option<String>>,
    color_console: bool,
    pub(super) console: super::natives::console_output::ConsoleOutput,
}

impl Administration {
    pub(super) fn new(
        state: SharedStartupState,
        sessions: Option<Sessions>,
        world: Option<ScriptWorld>,
        references: Rc<References>,
        listeners: Rc<Listeners>,
        color_console: bool,
    ) -> Self {
        let mut acl = Acl::default();
        acl.entry(CONSOLE, "command", Access::Allow, true);
        Self {
            state,
            sessions,
            world,
            references,
            listeners,
            acl: RefCell::new(acl),
            pools: RefCell::default(),
            registered: RefCell::default(),
            contexts: RefCell::default(),
            effects: RefCell::default(),
            player_output: RefCell::default(),
            color_console,
            console: super::natives::console_output::ConsoleOutput::default(),
        }
    }

    pub(super) fn handles(&self, name: &str) -> bool {
        BUILTINS
            .iter()
            .any(|&(builtin, _)| builtin.eq_ignore_ascii_case(name))
            || self.registered.borrow().contains_key(name)
    }

    pub(super) fn register(&self, resource: &str, name: &str, restricted: bool, handler: Function) {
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
            if command.resource == resource {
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
                unrestricted: !restricted,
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
            if entry.unrestricted {
                acl.entry(EVERYONE, &object, Access::Allow, false);
            }
            false
        });
    }

    pub(super) fn enumerate(&self, lua: &Lua, resource: Option<&str>) -> mlua::Result<Table> {
        let mut entries = Vec::new();
        if resource.is_none() {
            entries.extend(
                BUILTINS
                    .iter()
                    .map(|&(name, arity)| (name.to_owned(), String::new(), arity)),
            );
        }
        entries.extend(
            self.registered
                .borrow()
                .values()
                .filter(|command| resource.is_none_or(|resource| command.resource == resource))
                .map(|command| (command.name.clone(), command.resource.clone(), -1)),
        );
        entries.sort_by_cached_key(|(name, _, _)| name.to_ascii_lowercase());
        lua.create_sequence_from(
            entries
                .into_iter()
                .map(|(name, resource, arity)| {
                    let entry = lua.create_table_with_capacity(0, 3)?;
                    entry.raw_set("name", name)?;
                    entry.raw_set("resource", resource)?;
                    entry.raw_set("arity", arity)?;
                    Ok(entry)
                })
                .collect::<mlua::Result<Vec<_>>>()?,
        )
    }

    pub(super) fn principal_allowed(&self, principal: &str, object: &str) -> bool {
        self.acl.borrow().allowed(principal, object)
    }

    fn player_principals(&self, id: u16) -> Option<Vec<String>> {
        let identifiers = self.sessions.as_ref()?.player_identifiers(u32::from(id))?;
        Some(player_principals(id, &identifiers))
    }

    pub(super) fn player_allowed(&self, id: u16, object: &str) -> bool {
        self.player_principals(id)
            .is_some_and(|principals| self.allowed(&principals, object))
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

    pub(super) fn terminal(&self, input: ConsoleInput) {
        self.dispatch(input, vec![CONSOLE.to_owned()], 0, None);
    }

    pub(super) fn capture_console(&self, run: impl FnOnce()) -> String {
        let previous = self.player_output.replace(Some(String::new()));
        run();
        self.player_output.replace(previous).unwrap_or_default()
    }

    pub(super) fn player(&self, player: &PlayerSnapshot, line: &str) -> Option<String> {
        if let Some((id, identifiers)) = self
            .sessions
            .as_ref()
            .and_then(|sessions| sessions.command_principals(player))
            && let Some(input) = ConsoleInput::single(line)
        {
            let output = self.capture_console(|| {
                self.dispatch(input, player_principals(id, &identifiers), id, None)
            });
            return (!output.is_empty()).then_some(output);
        }
        None
    }

    pub(super) fn capturing_print(&self) -> bool {
        self.player_output.borrow().is_some()
    }

    pub(super) fn capture_print(&self, text: &str) -> bool {
        let mut capture = self.player_output.borrow_mut();
        let Some(output) = capture.as_mut() else {
            return false;
        };
        let limit = (MAX_PLAYER_OUTPUT - output.len()).min(text.len());
        output.push_str(&text[..text.floor_char_boundary(limit)]);
        true
    }

    pub(super) fn server_notice(&self, text: &str) {
        let terminal = terminal_text(text.as_bytes(), self.color_console);
        let terminal = String::from_utf8_lossy(&terminal);
        print!("{terminal}");
        self.console
            .record(&self.references, "trace", text.as_bytes());
    }

    fn console_output(&self, text: &str) {
        if !self.capture_print(text) {
            print!("{text}");
        }
    }

    fn diagnostic(&self, text: &str) {
        if !self.capture_print(text) {
            let terminal = terminal_text(text.as_bytes(), self.color_console);
            eprint!("{}", String::from_utf8_lossy(&terminal));
            self.console
                .record(&self.references, "cmd", text.as_bytes());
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
            if !self.capture_print(&line) {
                let terminal = terminal_text(line.as_bytes(), self.color_console);
                print!("{}", String::from_utf8_lossy(&terminal));
                self.console
                    .record(&self.references, "net", line.as_bytes());
            }
        }
    }

    pub(super) fn execute(&self, resource: &str, raw: &str) {
        let mut principals = self.contexts.borrow().last().cloned().unwrap_or_default();
        principals.push(format!("resource.{resource}"));
        if let Some(input) = ConsoleInput::single(raw) {
            self.dispatch(input, principals, 0, Some(resource));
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
            self.listeners.notify(&self.references, caller, &name);
        }
    }

    fn dispatch(
        &self,
        input: ConsoleInput,
        principals: Vec<String>,
        source: u16,
        caller: Option<&str>,
    ) {
        if self.contexts.borrow().len() >= MAX_NESTING {
            eprintln!("Console command nesting limit exceeded.");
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
        let ConsoleInput { name, raw, .. } = &input;
        let mut arities = BUILTINS
            .iter()
            .filter(|&&(builtin, _)| builtin.eq_ignore_ascii_case(name));
        let builtin = arities.clone().next().is_some();
        let handler = self
            .registered
            .borrow()
            .get(name)
            .map(|command| command.handler.clone());
        let convar = StartupState::read(&self.state)
            .convar(name.as_bytes())
            .is_some();
        if !builtin && handler.is_none() && !convar {
            if source == 0 {
                self.diagnostic(&format!("No such command {name}.\n"));
            }
            return;
        }
        if !self.allowed(&principals, &format!("command.{name}")) {
            self.diagnostic(&format!("Access denied for command {name}.\n"));
            return;
        }
        if let Some(&(_, wanted)) = arities.clone().next()
            && !arities.any(|&(_, arity)| usize::try_from(arity).ok() == Some(args.len()))
        {
            self.diagnostic(&format!(
                "Argument count mismatch (passed {}, wanted {wanted})\n",
                args.len()
            ));
            return;
        }
        if let Some(handler) = handler {
            self.contexts.borrow_mut().push(principals);
            self.run_handler(name, source, &input.args, raw, handler);
            self.contexts.borrow_mut().pop();
            return;
        }

        if ResourceCommand::argument_count(name).is_some() {
            self.queue(Effect::Resource(ResourceCommand::from_args(name, &args)));
            return;
        }
        match (name.as_str(), args.as_slice()) {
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
            ("onesync_showobjectids", []) => self.object_id_dump(),
            ("profiler", arguments) => {
                let report = {
                    let mut state = StartupState::write(&self.state);
                    let root = state.server_root.clone();
                    state.profiler.command(arguments, &root)
                };
                if !self.capture_print(&report) {
                    print!("{report}");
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
                    if !self.capture_print(&line) {
                        print!("{line}");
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
                    eprintln!("Access type needs to be 'allow' or 'deny'.");
                    return;
                };
                if principals
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(principal))
                {
                    eprintln!("Changing ones own access is not permitted.");
                    return;
                }
                self.acl
                    .borrow_mut()
                    .entry(principal, object, access, name == "add_ace");
            }
            ("add_principal" | "remove_principal", [child, parent]) => {
                self.acl
                    .borrow_mut()
                    .inherit(child, parent, name == "add_principal");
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
            ("add_filesystem_permission", [_, _, _]) => {
                self.diagnostic("add_filesystem_permission is only executable before the server finished execution.\n");
            }
            ("add_convar_permission", [resource, operation, variable]) => {
                if *operation == "read" && !private_convar(variable) {
                    StartupState::write(&self.state)
                        .grant_convar_read(resource, variable.as_bytes());
                }
            }
            ("set" | "setr" | "sets", [variable, value]) => {
                if let Some(field) = crate::metrics::Credentials::field(variable) {
                    if name == "set" && source == 0 && caller.is_none() {
                        let update = crate::metrics::CredentialUpdate::new(field, value);
                        StartupState::write(&self.state)
                            .perf_credentials
                            .update(&update);
                    }
                    return;
                }
                if name == "set" && variable.eq_ignore_ascii_case("rcon_password") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state).rcon_password = PlayersToken::new(value);
                    }
                    return;
                }
                if name == "set" && variable.eq_ignore_ascii_case("sv_playersToken") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state)
                            .set_players_token(PlayersToken::new(value));
                    }
                    return;
                }
                if name == "set" && variable.eq_ignore_ascii_case("sv_profileDataToken") {
                    if source == 0 && caller.is_none() {
                        StartupState::write(&self.state)
                            .set_profile_token(PlayersToken::new(value));
                    }
                    return;
                }
                let mode = match name.as_str() {
                    "setr" => ConvarMode::Replicated,
                    "sets" => ConvarMode::ServerInfo,
                    _ => ConvarMode::Plain,
                };
                self.update_convar(caller, variable, value, mode);
            }
            (_, [value]) if convar => {
                self.update_convar(caller, name, value, ConvarMode::Plain);
            }
            (_, []) if convar => {
                self.console_output(&format!(
                    "\"{name}\" is \"{}\"\n",
                    StartupState::read(&self.state).text_convar(name)
                ));
            }
            _ => {}
        }
    }

    fn queue(&self, effect: Effect) {
        let mut effects = self.effects.borrow_mut();
        if effects.len() == MAX_PENDING {
            eprintln!("Pending console command limit exceeded.");
        } else {
            effects.push_back(effect);
        }
    }

    fn run_handler(&self, name: &str, source: u16, args: &[String], raw: &str, handler: Function) {
        let Some(lua) = handler.weak_lua().try_upgrade() else {
            return;
        };
        let report = |result: mlua::Result<MultiValue>| {
            if let Err(error) = result {
                eprintln!("Console command callback failed: {error:#}");
            }
        };
        let result = (|| {
            let args = lua.create_sequence_from(args.iter().map(String::as_str))?;
            let values = MultiValue::from_vec(vec![
                Value::Integer(i64::from(source)),
                Value::Table(args),
                Value::String(lua.create_string(raw)?),
            ]);
            self.references
                .start_callback(&lua, None, handler, values, report)
        })();
        match result {
            Ok(Some(result)) => report(result),
            Ok(None) => {}
            Err(error) => eprintln!("Could not execute command {name:?}: {error:#}"),
        }
    }
}

fn player_principals(id: u16, identifiers: &[String]) -> Vec<String> {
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

pub(super) fn invalid_argument(hash: u32, position: usize) -> Error {
    Error::runtime(format!(
        "native {hash:016x}: Argument at index {position} was null."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ServerConfig, server::SpawnKind};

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
            Rc::default(),
            false,
        );
        let run = |command| {
            admin.player_output.replace(Some(String::new()));
            admin.terminal(ConsoleInput::single(command).unwrap());
            admin.player_output.take().unwrap()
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
}
