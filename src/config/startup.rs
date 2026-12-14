use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::de::IgnoredAny;

use crate::resources::ResourceCatalog;

use super::{
    ConvarMode, MAX_CLIENTS, PlayersToken, ServerConfig, SharedStartupState, StartupState,
    console_decimal,
};

const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 8 * MAX_FILE_BYTES;
const MAX_FILES: usize = 128;
const MAX_EXEC_DEPTH: usize = 32;
const MAX_COMMANDS: usize = 16_384;

const EARLY_CONVARS: &[&str] = &[
    "sv_maxclients",
    "sv_filterrequestcontrol",
    "sv_filterrequestcontrolsettletimer",
    "onesync",
    "onesync_enabled",
    "onesync_population",
    "netlib",
    "onesync_enableinfinity",
    "onesync_enablebeyond",
    "gamename",
    "sv_enforcegamebuild",
    "resources_usesystemchat",
];

#[derive(Clone, Debug)]
pub(crate) enum StartupCommand {
    Set {
        name: String,
        value: String,
        mode: ConvarMode,
    },
    Assign(ConsoleInput),
    PlayersToken(PlayersToken),
    RconPassword(PlayersToken),
    PerfCredentials(crate::metrics::CredentialUpdate),
    ProfileToken(PlayersToken),
    Console(ConsoleInput),
    Endpoint {
        tcp: bool,
        address: String,
    },
    Notice {
        message: String,
        early: bool,
    },
}

impl StartupCommand {
    pub(crate) fn apply(&self, state: &SharedStartupState) -> Option<&ConsoleInput> {
        match self {
            Self::Console(command) => return Some(command),
            Self::PlayersToken(token) => StartupState::write(state).set_players_token(*token),
            Self::RconPassword(token) => StartupState::write(state).rcon_password = *token,
            Self::PerfCredentials(update) => {
                StartupState::write(state).perf_credentials.update(update)
            }
            Self::ProfileToken(token) => StartupState::write(state).set_profile_token(*token),
            Self::Endpoint { .. } => {}
            Self::Set { name, value, mode } => {
                StartupState::write(state).update_convar(name.as_bytes(), value.as_bytes(), *mode);
            }
            Self::Assign(input) => {
                let name = &input.name;
                let value = &input.args[0];
                let mut state = StartupState::write(state);
                if state.convar(name.as_bytes()).is_some() || early_convar(name) {
                    state.update_convar(name.as_bytes(), value.as_bytes(), ConvarMode::Plain);
                } else {
                    crate::console::error!("No such command {name}.");
                }
            }
            Self::Notice { message, .. } => crate::console::error!("{message}"),
        }
        None
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ResourceCommand {
    Refresh,
    Start(String),
    Ensure(String),
    Stop(String),
    Restart(String),
}

impl ResourceCommand {
    pub(crate) fn argument_count(name: &str) -> Option<usize> {
        match name {
            "refresh" => Some(0),
            "start" | "ensure" | "stop" | "restart" => Some(1),
            _ => None,
        }
    }

    pub(crate) fn from_args(name: &str, args: &[&str]) -> Self {
        match name {
            "refresh" => Self::Refresh,
            "start" => Self::Start(args[0].to_owned()),
            "ensure" => Self::Ensure(args[0].to_owned()),
            "stop" => Self::Stop(args[0].to_owned()),
            "restart" => Self::Restart(args[0].to_owned()),
            _ => unreachable!("validated resource command"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConsoleInput {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    pub(crate) raw: String,
}

impl ConsoleInput {
    pub(crate) fn line(line: &str) -> impl Iterator<Item = Self> + '_ {
        split_commands(line).into_iter().filter_map(Self::single)
    }

    pub(crate) fn single(raw: &str) -> Option<Self> {
        let mut tokens = tokenize(raw.trim_end_matches(['\r', '\n'])).into_iter();
        Some(Self {
            name: tokens.next()?.to_ascii_lowercase(),
            args: tokens.collect(),
            raw: raw.trim_end_matches(['\r', '\n']).to_owned(),
        })
    }

    fn from_args(name: &str, args: &[&str], raw: Option<&str>) -> Self {
        Self {
            name: name.to_ascii_lowercase(),
            args: args.iter().map(|value| (*value).to_owned()).collect(),
            raw: raw.map_or_else(
                || {
                    std::iter::once(name.to_owned())
                        .chain(args.iter().map(|value| {
                            if value.is_empty() || value.contains([' ', '\t', '"']) {
                                format!("\"{}\"", value.replace('"', "\\\""))
                            } else {
                                (*value).to_owned()
                            }
                        }))
                        .collect::<Vec<_>>()
                        .join(" ")
                },
                str::to_owned,
            ),
        }
    }
}

enum Command {
    Exec(String),
    Database(String),
    License(zeroize::Zeroizing<String>),
    Action(StartupCommand),
}

struct ConfigFile {
    path: PathBuf,
    commands: Vec<Command>,
}

type Files = HashMap<String, Option<ConfigFile>>;

#[cfg(test)]
fn configure(config: &mut ServerConfig, arguments: &[OsString], root: &Path) -> Result<()> {
    configure_with_license(config, arguments, root, None)
}

pub(super) fn configure_with_license(
    config: &mut ServerConfig,
    arguments: &[OsString],
    root: &Path,
    mut license: Option<&mut zeroize::Zeroizing<String>>,
) -> Result<()> {
    let tokens: Vec<_> = arguments
        .iter()
        .map(|arg| {
            arg.to_str()
                .context("startup command arguments must be UTF-8")
        })
        .collect::<Result<_>>()?;
    ensure!(
        tokens
            .first()
            .is_some_and(|arg| arg.starts_with('+') && arg.len() > 1),
        "expected +exec or +set after the optional TOML path"
    );

    config.txadmin = crate::scripting::txadmin::Intercom::from_args(arguments);
    config.convars = std::mem::take(&mut config.convars)
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect();
    let mut commands = Vec::new();
    let mut known: HashSet<_> = config.convars.keys().cloned().collect();
    let mut remaining = tokens.as_slice();
    while let Some((token, rest)) = remaining.split_first() {
        remaining = rest;
        let Some(command) = token.strip_prefix('+').filter(|name| !name.is_empty()) else {
            continue;
        };
        if let Some(count) = license_arguments(command, remaining) {
            ensure!(
                license.is_none(),
                "use an executed private CFG or CFX_BENCH_LICENSE_KEY for the Cfx license"
            );
            commands.push(Command::License(remaining[count - 1].to_owned().into()));
            remaining = &remaining[count..];
            continue;
        }
        if command == "set"
            && let [name, value, tail @ ..] = remaining
        {
            let name = name.to_ascii_lowercase();
            if name == "mysql_connection_string" {
                config.database_url.0 = Some((*value).to_owned());
            } else if name == "sv_playerstoken" {
                config.players_token = PlayersToken::new(value);
            } else if name == "rcon_password" {
                config.rcon_password = PlayersToken::new(value);
            } else if crate::metrics::Credentials::field(&name).is_some() {
                config.convars.insert(name, (*value).to_owned());
            } else if name == "sv_profiledatatoken" {
                config.profile_token = PlayersToken::new(value);
            } else if !private_convar(&name) {
                set_early(config, &name, value);
                known.insert(name);
            }
            remaining = tail;
            continue;
        }
        let lower = command.to_ascii_lowercase();
        if matches!(lower.as_str(), "set" | "setr" | "sets")
            && let [name, _, tail @ ..] = remaining
            && private_convar(name)
        {
            remaining = tail;
            continue;
        }
        if private_convar(command)
            && let [_, tail @ ..] = remaining
        {
            remaining = tail;
            continue;
        }
        let end = remaining
            .iter()
            .position(|arg| arg.starts_with('+'))
            .unwrap_or(remaining.len());
        let (args, tail) = remaining.split_at(end);
        remaining = tail;
        if let Some(command) = parse_command(command, args, None) {
            commands.push(command);
        }
    }

    let files = load_files(config, root, &commands)?;
    let mut replay = Vec::new();
    let mut remaining = MAX_COMMANDS;
    expand(
        &commands,
        &files,
        &mut Vec::new(),
        &mut remaining,
        &mut replay,
        &mut config.database_url,
        &mut license,
    )?;
    early_pass(config, &commands, &files, &mut known);
    for action in &replay {
        if let StartupCommand::Endpoint { tcp, address } = action {
            let protocol = if *tcp { "TCP" } else { "UDP" };
            let parsed = address
                .parse()
                .with_context(|| format!("invalid {protocol} endpoint {address:?}"))?;
            if *tcp {
                config.tcp_endpoints.push(parsed);
            } else {
                config.udp_endpoints.push(parsed);
            }
        }
    }
    if config.portable && config.local_game {
        let mode = config
            .convars
            .get("onesync")
            .map(|s| s.to_ascii_lowercase());
        if let Some(mode) = mode.as_deref() {
            config.local_onesync = !matches!(mode, "off" | "false" | "0");
            config.local_onesync_big = matches!(mode, "on" | "true" | "1");
            config.local_onesync_extended_ids = config.local_onesync_big;
        }
        if config.local_onesync && config.max_clients() > super::MAX_LOCAL_ONESYNC_CLIENTS {
            config.local_onesync_big = true;
            config.local_onesync_extended_ids = true;
        }
        config.local_onesync_population = config.local_onesync
            && config
                .convars
                .get("onesync_population")
                .map_or(config.local_onesync_population, |value| {
                    super::console_bool(value)
                });
        for address in config
            .tcp_endpoints
            .iter_mut()
            .chain(&mut config.udp_endpoints)
        {
            if address.ip().is_unspecified() {
                crate::console::error!(
                    "Portable preview limits wildcard endpoint {address} to loopback"
                );
                address.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
            }
        }
    }
    if config.portable && config.database_url.0.is_some() {
        config.local_oxmysql = true;
        config
            .node_module_sha256
            .entry("oxmysql".into())
            .or_insert_with(|| super::OXMYSQL_HASH.into());
    }
    config.startup_commands = replay;
    config.validate().context("invalid startup configuration")
}

fn early_pass(
    config: &mut ServerConfig,
    commands: &[Command],
    files: &Files,
    known: &mut HashSet<String>,
) {
    let mut blocks = VecDeque::from([commands]);
    let mut variables = HashMap::<String, (&str, bool)>::new();
    while let Some(block) = blocks.pop_front() {
        for command in block {
            match command {
                Command::Exec(name) => {
                    if let Some(file) = &files[name] {
                        blocks.push_back(&file.commands);
                    } else if !name.starts_with('@') {
                        crate::console::error!("No such config file: {name}");
                    }
                }
                Command::Action(StartupCommand::Set { name, value, mode }) => {
                    let entry = variables
                        .entry(name.to_ascii_lowercase())
                        .or_insert(("", false));
                    *entry = (value, entry.1 || matches!(mode, ConvarMode::ServerInfo));
                }
                Command::Action(StartupCommand::Assign(input)) => {
                    let name = &input.name;
                    let value = &input.args[0];
                    let normalized = name.to_ascii_lowercase();
                    if let Some(entry) = variables.get_mut(&normalized) {
                        entry.0 = value;
                    } else if known.contains(&normalized) || early_convar(&normalized) {
                        set_early(config, &normalized, value);
                        known.insert(normalized);
                    }
                }
                Command::Action(StartupCommand::Notice {
                    message,
                    early: true,
                }) => {
                    crate::console::error!("{message}");
                }
                _ => {}
            }
        }
    }
    for (name, (value, server_info)) in variables {
        if !server_info {
            set_early(config, &name, value);
        }
    }
}

fn set_early(config: &mut ServerConfig, name: &str, value: &str) {
    match name {
        "sv_hostname" => config.hostname = value.to_owned(),
        "sv_maxclients" => {
            if let Some(clients) =
                console_decimal(value.as_bytes()).and_then(|n| u16::try_from(n).ok())
                && (1..=MAX_CLIENTS).contains(&clients)
            {
                config.max_clients = Some(clients);
            }
        }
        "gametype" => config.gametype = Some(value.to_owned()),
        "mapname" => config.mapname = Some(value.to_owned()),
        _ => {
            config.convars.insert(name.to_owned(), value.to_owned());
        }
    }
}

fn early_convar(name: &str) -> bool {
    EARLY_CONVARS
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(name))
}

pub(crate) fn private_convar(name: &str) -> bool {
    crate::metrics::Credentials::field(name).is_some()
        || [
            "mysql_connection_string",
            "sv_licensekey",
            "sv_licensekeytoken",
            "sv_playersToken",
            "sv_profileDataToken",
            "sv_tebexSecret",
            "steam_webApiKey",
            "rcon_password",
            "txAdmin-luaComToken",
        ]
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(name))
}

fn load_files(config: &ServerConfig, root: &Path, commands: &[Command]) -> Result<Files> {
    fn exec_names(commands: &[Command]) -> impl Iterator<Item = &String> {
        commands.iter().filter_map(|command| match command {
            Command::Exec(name) => Some(name),
            Command::Action(_) | Command::Database(_) | Command::License(_) => None,
        })
    }

    let mut pending: VecDeque<_> = exec_names(commands).cloned().collect();
    let mut files = Files::new();
    let mut catalog = None;
    let mut bytes_remaining = MAX_TOTAL_BYTES;
    while let Some(name) = pending.pop_front() {
        if files.contains_key(&name) {
            continue;
        }
        ensure!(
            files.len() < MAX_FILES,
            "too many startup configuration files"
        );
        if name.starts_with('@') && catalog.is_none() {
            catalog = Some(ResourceCatalog::from_config(config)?);
        }
        let file = load_file(root, catalog.as_ref(), &name, &mut bytes_remaining)?;
        if let Some(file) = &file {
            pending.extend(exec_names(&file.commands).cloned());
        }
        files.insert(name, file);
    }
    Ok(files)
}

fn load_file(
    root: &Path,
    catalog: Option<&ResourceCatalog>,
    name: &str,
    bytes_remaining: &mut u64,
) -> Result<Option<ConfigFile>> {
    if name.is_empty() {
        return Ok(None);
    }
    let (requested, boundary) = if let Some(reference) = name.strip_prefix('@') {
        let Some((resource, file)) = reference.split_once(['/', '\\']) else {
            return Ok(None);
        };
        let Some(definition) = catalog.and_then(|catalog| catalog.resource(resource)) else {
            return Ok(None);
        };
        let Ok(relative) = crate::scripting::manifest::relative_path(file) else {
            return Ok(None);
        };
        (definition.root.join(relative), Some(&definition.root))
    } else {
        (root.join(name), None)
    };
    let path = match requested.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot resolve config {name}")),
    };
    if let Some(directory) = boundary
        && (!path.starts_with(directory)
            || !path.is_file()
            || path
                .file_name()
                .is_some_and(|file| file.eq_ignore_ascii_case(".fxap")))
    {
        return Ok(None);
    }
    ensure!(path.is_file(), "not a regular configuration file: {name}");
    let limit = MAX_FILE_BYTES.min(*bytes_remaining);
    let mut bytes = Vec::new();
    File::open(&path)
        .with_context(|| format!("cannot open config {name}"))?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read config {name}"))?;
    ensure!(
        bytes.len() as u64 <= limit,
        "startup config byte limit exceeded: {name}"
    );
    *bytes_remaining -= bytes.len() as u64;
    let mut commands = Vec::new();
    for line in bytes.split(|byte| matches!(byte, b'\r' | b'\n')) {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        for command in split_commands(line) {
            let tokens = tokenize(command);
            if let Some((name, args)) = tokens.split_first() {
                let args: Vec<_> = args.iter().map(String::as_str).collect();
                if let Some(command) = parse_command(name, &args, Some(command)) {
                    commands.push(command);
                }
            }
        }
        ensure!(
            commands.len() <= MAX_COMMANDS,
            "too many commands in config {name}"
        );
    }
    Ok(Some(ConfigFile { path, commands }))
}

fn expand<'a>(
    commands: &[Command],
    files: &'a Files,
    stack: &mut Vec<&'a Path>,
    remaining: &mut usize,
    replay: &mut Vec<StartupCommand>,
    database: &mut super::DatabaseUrl,
    license: &mut Option<&mut zeroize::Zeroizing<String>>,
) -> Result<()> {
    for command in commands {
        ensure!(*remaining > 0, "startup command limit exceeded");
        *remaining -= 1;
        match command {
            Command::Database(url) => database.0 = Some(url.clone()),
            Command::License(value) => match license {
                Some(key) => **key = value.clone(),
                None => replay.push(license_notice()),
            },
            Command::Action(action) => replay.push(action.clone()),
            Command::Exec(name) => {
                let Some(file) = &files[name] else {
                    replay.push(StartupCommand::Notice {
                        message: format!("No such config file: {name}"),
                        early: false,
                    });
                    continue;
                };
                ensure!(
                    stack.len() < MAX_EXEC_DEPTH,
                    "nested exec depth limit exceeded: {name}"
                );
                ensure!(!stack.contains(&file.path.as_path()), "cyclic exec: {name}");
                stack.push(&file.path);
                expand(
                    &file.commands,
                    files,
                    stack,
                    remaining,
                    replay,
                    database,
                    license,
                )?;
                stack.pop();
            }
        }
    }
    Ok(())
}

fn license_arguments(name: &str, args: &[&str]) -> Option<usize> {
    let (key, count) = if ["set", "sets", "setr"]
        .iter()
        .any(|verb| name.eq_ignore_ascii_case(verb))
    {
        (*args.first()?, 2)
    } else {
        (name, 1)
    };
    (args.len() >= count && key.eq_ignore_ascii_case("sv_licenseKey")).then_some(count)
}

fn license_notice() -> StartupCommand {
    StartupCommand::Notice {
        message: "sv_licenseKey ignored: svadhesive is not active in Rust. No Cfx server license authentication, Adhesive anti-cheat or Asset Escrow verification.".into(),
        early: false,
    }
}

fn parse_command(name: &str, args: &[&str], raw: Option<&str>) -> Option<Command> {
    if let Some(count) = license_arguments(name, args) {
        return Some(Command::License(args[count - 1].to_owned().into()));
    }
    let lower = name.to_ascii_lowercase();
    if let ("set", [key, url]) = (lower.as_str(), args)
        && key.eq_ignore_ascii_case("mysql_connection_string")
    {
        return Some(Command::Database((*url).to_owned()));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("rcon_password")
    {
        return Some(Command::Action(StartupCommand::RconPassword(
            PlayersToken::new(value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("sv_playersToken")
    {
        return Some(Command::Action(StartupCommand::PlayersToken(
            PlayersToken::new(value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && let Some(field) = crate::metrics::Credentials::field(name)
    {
        return Some(Command::Action(StartupCommand::PerfCredentials(
            crate::metrics::CredentialUpdate::new(field, value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("sv_profileDataToken")
    {
        return Some(Command::Action(StartupCommand::ProfileToken(
            PlayersToken::new(value),
        )));
    }
    if let [value] = args
        && ((matches!(lower.as_str(), "sv_master1" | "sv_master2" | "sv_master3")
            && value.is_empty())
            || (lower == "sv_registermulticastdns"
                && matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "off")))
    {
        return Some(Command::Action(StartupCommand::Set {
            name: lower,
            value: (*value).to_owned(),
            mode: ConvarMode::Plain,
        }));
    }
    let (wanted, early) = match lower.as_str() {
        "set" | "setr" | "sets" => (2, true),
        "exec" => (1, true),
        "endpoint_add_tcp" | "endpoint_add_udp" => (1, false),
        command if let Some(count) = ResourceCommand::argument_count(command) => (count, false),
        _ => {
            if private_convar(name) {
                return None;
            }
            return Some(Command::Action(match args {
                [_] => StartupCommand::Assign(ConsoleInput::from_args(name, args, raw)),
                _ => StartupCommand::Console(ConsoleInput::from_args(name, args, raw)),
            }));
        }
    };
    if args.len() != wanted {
        return Some(Command::Action(StartupCommand::Notice {
            message: format!(
                "Argument count mismatch (passed {}, wanted {wanted})",
                args.len()
            ),
            early,
        }));
    }
    let action = match lower.as_str() {
        "exec" => return Some(Command::Exec(args[0].to_owned())),
        "endpoint_add_tcp" | "endpoint_add_udp" => StartupCommand::Endpoint {
            tcp: lower == "endpoint_add_tcp",
            address: args[0].to_owned(),
        },
        command if ResourceCommand::argument_count(command).is_some() => {
            StartupCommand::Console(ConsoleInput::from_args(name, args, raw))
        }
        _ if private_convar(args[0]) || args[0].contains('\0') => return None,
        _ => StartupCommand::Set {
            name: args[0].to_owned(),
            value: args[1].to_owned(),
            mode: match lower.as_str() {
                "sets" => ConvarMode::ServerInfo,
                "setr" => ConvarMode::Replicated,
                _ => ConvarMode::Plain,
            },
        },
    };
    Some(Command::Action(action))
}

fn json_prefix(text: &str) -> Option<usize> {
    if !text.starts_with(['[', '{']) {
        return None;
    }
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<IgnoredAny>();
    values.next()?.ok()?;
    Some(values.byte_offset())
}

fn split_commands(mut line: &str) -> Vec<&str> {
    let mut commands = Vec::new();
    while !line.is_empty() {
        let mut quoted = false;
        let mut end = 0;
        while let Some(&next) = line.as_bytes().get(end) {
            if !quoted
                && matches!(next, b'[' | b'{')
                && (end == 0 || line.as_bytes()[end - 1] <= b' ')
                && let Some(length) = json_prefix(&line[end..])
            {
                end += length;
                continue;
            }
            if next == b'"' {
                quoted = !quoted;
            } else if next == b';' && !quoted {
                break;
            }
            end += 1;
        }
        commands.push(&line[..end]);
        line = line.get(end + 1..).unwrap_or_default();
    }
    commands
}

fn tokenize(mut command: &str) -> Vec<String> {
    let mut args = Vec::new();
    loop {
        command = command.trim_start_matches(|c| c <= ' ');
        if command.is_empty() || command.starts_with("//") || command.starts_with('#') {
            return args;
        }
        if let Some(comment) = command.strip_prefix("/*") {
            let Some((_, rest)) = comment.split_once("*/") else {
                return args;
            };
            command = rest;
            continue;
        }
        if let Some(quoted) = command.strip_prefix('"') {
            let (argument, rest) = quoted_argument(quoted);
            args.push(argument);
            command = rest;
        } else {
            let end = json_prefix(command).unwrap_or_else(|| {
                command
                    .find(|c| c <= ' ' || c == '"')
                    .unwrap_or(command.len())
            });
            args.push(command[..end].to_owned());
            command = &command[end..];
        }
    }
}

fn quoted_argument(mut text: &str) -> (String, &str) {
    let mut value = String::new();
    while let Some((part, rest)) = text.split_once('"') {
        if let Some(unescaped) = part.strip_suffix('\\') {
            value.push_str(unescaped);
            value.push('"');
            text = rest;
        } else {
            value.push_str(part);
            return (value, rest);
        }
    }
    value.push_str(text);
    (value, "")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn exec_resource_cfg_replays_nested_commands_before_start() -> Result<()> {
        let root = tempfile::tempdir()?;
        let resources = root.path().join("custom");
        let menu = resources.join("[scripts]/vMenu.Enhanced");
        fs::create_dir_all(menu.join("config"))?;
        fs::write(
            menu.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        fs::write(
            root.path().join("server.cfg"),
            "exec \"@vMenu.Enhanced/config/configuration.cfg\"\nensure vMenu.Enhanced",
        )?;
        fs::write(
            menu.join("config/configuration.cfg"),
            "setr menu_enabled true\nexec @vMenu.Enhanced/config/permissions.cfg",
        )?;
        fs::write(
            menu.join("config/permissions.cfg"),
            "add_ace group.admin menu.use allow",
        )?;
        let mut config = ServerConfig {
            resources_dir: resources,
            ..Default::default()
        };
        let args = ["+exec", "server.cfg"].map(OsString::from);
        configure(&mut config, &args, root.path())?;
        assert_eq!(config.convars["menu_enabled"], "true");
        assert!(matches!(config.startup_commands.as_slice(), [
            StartupCommand::Set {mode: ConvarMode::Replicated, ..},
            StartupCommand::Console(ace),
            StartupCommand::Console(start)
        ] if ace.name == "add_ace" && start.name == "ensure"));
        fs::write(
            menu.join("config/permissions.cfg"),
            "exec @vMenu.Enhanced/config/./configuration.cfg",
        )?;
        assert!(
            configure(&mut config, &args, root.path())
                .unwrap_err()
                .to_string()
                .contains("cyclic exec")
        );
        Ok(())
    }

    #[test]
    fn missing_and_nonlocal_resource_configs_are_not_executed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let menu = root.path().join("menu");
        fs::create_dir(&menu)?;
        fs::write(menu.join("fxmanifest.lua"), "game 'gta5'")?;
        fs::write(root.path().join("outside.cfg"), "set escaped true")?;
        fs::write(menu.join(".fxap"), "set escaped true")?;
        let mut config = ServerConfig {
            resources_dir: root.path().into(),
            ..Default::default()
        };
        for path in [
            "@missing/file.cfg",
            "@menu/missing.cfg",
            "@menu",
            "@menu/../outside.cfg",
            "@menu//outside.cfg",
            "@menu/.fxap",
        ] {
            configure(
                &mut config,
                &["+exec", path].map(OsString::from),
                root.path(),
            )?;
            assert!(
                matches!(config.startup_commands.as_slice(), [StartupCommand::Notice { message, .. }] if message == &format!("No such config file: {path}"))
            );
        }
        Ok(())
    }

    #[test]
    fn external_profile_applies_cfg_without_leaking_sql() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path();
        fs::write(path.join("node.exe"), "")?;
        fs::write(
            path.join("server.cfg"),
            "endpoint_add_tcp 0.0.0.0:30120\nendpoint_add_udp 0.0.0.0:30120\nsv_filterRequestControl 2\nexec sql.cfg\n",
        )?;
        fs::write(
            path.join("sql.cfg"),
            "set mysql_connection_string \"mysql://user:private_test@localhost/schema\"\n",
        )?;
        for mode in ["on", "legacy", "off"] {
            let mut config = ServerConfig::default();
            config.portable_profile(path, true, true);
            configure(
                &mut config,
                &["+set", "onesync", mode, "+exec", "server.cfg"].map(OsString::from),
                path,
            )?;
            assert_eq!(config.local_onesync, mode != "off");
            assert_eq!(config.startup_convars()["onesync"], mode);
            assert!(config.tcp_endpoints[0].ip().is_loopback());
            assert!(config.udp_endpoints[0].ip().is_loopback());
            assert!(config.local_oxmysql);
            assert_eq!(config.json_decode_bytes["es_extended"], 1_300_000);
            assert_eq!(
                config.node_module_sha256["oxmysql"],
                crate::config::OXMYSQL_HASH
            );
            assert!(!format!("{config:?}").contains("private_test"));
            let state = StartupState::new(&config);
            for command in &config.startup_commands {
                assert!(command.apply(&state).is_none());
            }
            let state = StartupState::read(&state);
            assert_eq!(state.text_convar("sv_filterRequestControl"), "2");
            assert!(state.convar(b"mysql_connection_string").is_none());
        }
        Ok(())
    }

    #[test]
    fn portable_toml_keeps_user_defaults_and_honours_explicit_cfg_overrides() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let executable = root.join("custom-node.exe");
        fs::write(&executable, [])?;
        let mut config = ServerConfig {
            local_game: true,
            local_voice: false,
            local_onesync: true,
            local_onesync_population: false,
            onesync_dictionary: Some(root.join("dict.bin")),
            node_executable: Some(executable.clone()),
            ..Default::default()
        };
        config
            .json_decode_bytes
            .insert("es_extended".into(), 1_300_000);
        config.portable_profile(root, false, false);
        configure(
            &mut config,
            &["+set", "sv_hostname", "Local"].map(OsString::from),
            root,
        )?;
        assert!(!config.local_voice);
        assert!(config.local_onesync);
        assert!(!config.local_onesync_population);
        assert_eq!(config.node_executable, Some(executable));
        assert_eq!(config.json_decode_bytes["es_extended"], 1_300_000);
        assert!(config.start_resources.is_empty());
        fs::write(
            root.join("server.cfg"),
            concat!(
                "sv_master1 \"\"\nsv_registerMulticastDns false\nsv_maxclients 64\n",
                "onesync on\nset onesync_population true\nset mysql_connection_string \"private-dsn\"\n"
            ),
        )?;
        configure(
            &mut config,
            &["+exec", "server.cfg"].map(OsString::from),
            root,
        )?;
        assert_eq!(config.max_clients(), 64);
        assert!(config.local_onesync_big && config.local_onesync_extended_ids);
        assert!(config.local_onesync_population && config.local_oxmysql);
        assert_eq!(
            config.node_module_sha256["oxmysql"],
            crate::config::OXMYSQL_HASH
        );
        assert_eq!(config.convars["sv_master1"], "");
        assert_eq!(config.convars["sv_registermulticastdns"], "false");
        assert!(!format!("{config:?}").contains("private-dsn"));
        Ok(())
    }

    #[test]
    fn escrow_uses_only_the_last_private_cfg_license_without_replay() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join("server.cfg"),
            "sets SV_LICENSEKEY ignored_private_fixture\nexec inner.cfg\n",
        )?;
        fs::write(
            root.path().join("inner.cfg"),
            "sv_licenseKey \"last_private_fixture\"\nset sample ok\n",
        )?;
        let mut config = ServerConfig::default();
        let mut key = zeroize::Zeroizing::new(String::new());
        configure_with_license(
            &mut config,
            &["+exec", "server.cfg"].map(OsString::from),
            root.path(),
            Some(&mut key),
        )?;
        assert_eq!(key.as_str(), "last_private_fixture");
        assert!(!format!("{config:?}").contains("private_fixture"));
        assert!(!config.startup_convars().contains_key("sv_licensekey"));
        for args in [
            vec!["+set", "SV_LICENSEKEY", "+private_fixture"],
            vec!["+sv_licenseKey", "private_fixture"],
        ] {
            let args = args.into_iter().map(OsString::from).collect::<Vec<_>>();
            let error = configure_with_license(&mut config, &args, root.path(), Some(&mut key))
                .expect_err("credentials in process arguments should be rejected");
            assert!(!format!("{error:#}").contains("private_fixture"));
        }
        Ok(())
    }

    #[test]
    fn license_settings_warn_without_replaying_secrets() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join("server.cfg"),
            "set sv_licenseKey private_fixture",
        )?;
        for args in [
            vec!["+exec", "server.cfg"],
            vec!["+set", "SV_LICENSEKEY", "+private_fixture"],
            vec!["+sv_licenseKey", "private_fixture"],
        ] {
            let mut config = ServerConfig::default();
            let args = args.into_iter().map(OsString::from).collect::<Vec<_>>();
            configure(&mut config, &args, root.path())?;
            assert!(!format!("{config:?}").contains("private_fixture"));
            assert!(matches!(
                config.startup_commands.as_slice(),
                [StartupCommand::Notice { message, early: false }] if message.contains("svadhesive")
            ));
        }
        Ok(())
    }

    #[test]
    fn resolves_cli_sets_before_cfg_and_ignores_private_convars() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join("server.cfg"),
            "set value cfg\nsets rcon_password should_not_be_exposed\nsv_licenseKey should_not_be_exposed\n",
        )?;
        let mut config = ServerConfig::default();
        let arguments = [
            "+exec",
            "server.cfg",
            "+set",
            "value",
            "cli",
            "+set",
            "Steam_webApiKey",
            "+should_not_be_exposed",
        ]
        .map(OsString::from);
        configure(&mut config, &arguments, root.path())?;
        assert!(!format!("{config:?}").contains("should_not_be_exposed"));
        let state = StartupState::new(&config);
        assert_eq!(StartupState::read(&state).text_convar("value"), "cfg");
        for command in &config.startup_commands {
            assert!(command.apply(&state).is_none());
        }
        let state = StartupState::read(&state);
        for name in ["rcon_password", "sv_licenseKey", "steam_webApiKey"] {
            assert!(state.convar(name.as_bytes()).is_none());
            assert!(!state.server_info().contains_key(name));
        }
        Ok(())
    }

    #[test]
    fn rejects_cyclic_exec_without_starting_resources() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("a.cfg"), "ensure probe\nexec b.cfg")?;
        fs::write(root.path().join("b.cfg"), "exec ./a.cfg")?;
        let mut config = ServerConfig::default();
        let args = ["+exec", "a.cfg"].map(OsString::from);
        let error = configure(&mut config, &args, root.path()).unwrap_err();
        assert!(error.to_string().contains("cyclic exec"));
        assert!(config.startup_commands.is_empty());
        Ok(())
    }

    #[test]
    fn loads_cli_only_without_requiring_toml() -> Result<()> {
        let arguments = [
            "+set",
            "sv_hostname",
            "CLI server",
            "+set",
            "sv_maxclients",
            "8",
            "+set",
            "resources_useSystemChat",
            "0",
        ]
        .map(OsString::from);
        let config = ServerConfig::load_args(&arguments, None)?;
        assert!(config.server_root.is_absolute());
        assert_eq!(config.resources_dir, config.server_root.join("resources"));
        assert_eq!(config.max_clients(), 8);
        assert!(!config.use_system_chat());
        assert_eq!(config.startup_convars()["sv_hostname"], "CLI server");
        Ok(())
    }

    #[test]
    fn txadmin_child_hides_monitor_credentials() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut config = ServerConfig::default();
        let args = [
            "+set",
            "sv_allowlistInstructions",
            "",
            "+sets",
            "txAdmin-version",
            "8.1.2",
            "+set",
            "txAdmin-luaComHost",
            "127.0.0.1:40120",
            "+set",
            "txAdmin-luaComToken",
            "test-token",
            "+set",
            "txAdminServerMode",
            "true",
        ]
        .map(OsString::from);
        configure(&mut config, &args, root.path())?;
        let vars = config.startup_convars();
        assert_eq!(vars["txadminservermode"], "true");
        assert_eq!(vars["sv_allowlistinstructions"], "");
        assert!(matches!(
            config.startup_commands.as_slice(),
            [StartupCommand::Set { name, value, .. }]
                if name.eq_ignore_ascii_case("txadmin-version") && value == "8.1.2"
        ));
        assert!(!vars.contains_key("txadmin-luacomtoken"));
        assert!(config.txadmin.is_some());
        assert!(!format!("{config:?}").contains("test-token"));
        Ok(())
    }
}
