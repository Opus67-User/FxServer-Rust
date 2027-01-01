mod parser;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use parser::{license_arguments, parse_command, split_commands, tokenize};

use crate::resources::{ResourceCatalog, StartupCatalog};

use super::{
    ConvarMode, MAX_CLIENTS, PlayersToken, ServerConfig, SharedStartupState, StartupState,
    VOICE_ADMIN_PASSWORD, console_decimal,
};

const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 8 * MAX_FILE_BYTES;
const MAX_FILES: usize = 128;
const MAX_EXEC_DEPTH: usize = 32;
const MAX_COMMANDS: usize = 16_384;

const EARLY_CONVARS: &[&str] = &[
    "sv_maxclients",
    "sv_registermulticastdns",
    "sv_filterrequestcontrol",
    "sv_filterrequestcontrolsettletimer",
    "sv_enablefogofwar",
    "sv_shotcheck",
    "sv_lineofsight",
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
    VoiceAdminPassword(PlayersToken),
    PerfCredentials(crate::metrics::CredentialUpdate),
    ProfileToken(PlayersToken),
    Console(ConsoleInput),
    Exec(Vec<StartupCommand>),
    FilePermission([String; 3]),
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
    pub(crate) fn flatten(commands: &[Self]) -> Vec<&Self> {
        let mut flat = Vec::new();
        for command in commands {
            match command {
                Self::Exec(file) => flat.extend(Self::flatten(file)),
                command => flat.push(command),
            }
        }
        flat
    }

    pub(crate) fn apply(&self, state: &SharedStartupState) -> Option<&ConsoleInput> {
        match self {
            Self::Console(command) => return Some(command),
            Self::PlayersToken(token) => StartupState::write(state).set_players_token(*token),
            Self::RconPassword(token) => StartupState::write(state).rcon_password = *token,
            Self::VoiceAdminPassword(token) => {
                StartupState::write(state).voice_admin_password = *token;
            }
            Self::PerfCredentials(update) => {
                StartupState::write(state).perf_credentials.update(update)
            }
            Self::ProfileToken(token) => StartupState::write(state).set_profile_token(*token),
            Self::Endpoint { .. } | Self::Exec(_) | Self::FilePermission(_) => {}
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
    pub(crate) typed: String,
    pub(crate) args: Vec<String>,
    pub(crate) raw: String,
}

impl ConsoleInput {
    pub(crate) fn line(line: &str) -> impl Iterator<Item = Self> + '_ {
        split_commands(line).filter_map(Self::single)
    }

    pub(crate) fn single(raw: &str) -> Option<Self> {
        let mut tokens = tokenize(raw.trim_end_matches(['\r', '\n'])).into_iter();
        let typed = tokens.next()?;
        Some(Self {
            name: typed.to_ascii_lowercase(),
            typed,
            args: tokens.collect(),
            raw: raw.trim_end_matches(['\r', '\n']).to_owned(),
        })
    }

    fn from_args(name: &str, args: &[&str], raw: Option<&str>) -> Self {
        Self {
            name: name.to_ascii_lowercase(),
            typed: name.to_owned(),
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
    License(zeroize::Zeroizing<String>),
    Tebex(zeroize::Zeroizing<String>),
    Action(StartupCommand),
}

struct ConfigFile {
    path: PathBuf,
    commands: Vec<Command>,
}

type Files = HashMap<String, Option<Rc<ConfigFile>>>;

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
            remaining = tail;
            if name == "sv_playerstoken" {
                config.players_token = PlayersToken::new(value);
            } else if name == "rcon_password" {
                config.rcon_password = PlayersToken::new(value);
            } else if name.eq_ignore_ascii_case(VOICE_ADMIN_PASSWORD) {
                config.voice_admin_password = PlayersToken::new(value);
            } else if crate::metrics::Credentials::field(&name).is_some() {
                config.convars.insert(name, (*value).to_owned());
            } else if name == "sv_profiledatatoken" {
                config.profile_token = PlayersToken::new(value);
            } else if !private_convar(&name) {
                set_early(config, &name, value);
                known.insert(name);
                if value.starts_with('+') {
                    remaining = &rest[1..];
                }
            }
            continue;
        }
        let lower = command.to_ascii_lowercase();
        if matches!(lower.as_str(), "set" | "seta" | "setr" | "sets")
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

    let (files, catalog) = load_files(config, root, &commands)?;
    let mut replay = Vec::new();
    let mut remaining = MAX_COMMANDS;
    expand(
        &commands,
        &files,
        &mut Vec::new(),
        &mut remaining,
        &mut replay,
        config,
        &mut license,
    )?;
    early_pass(config, &commands, &files, &mut known);
    for action in StartupCommand::flatten(&replay) {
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
        if config.is_redm() {
            config.local_onesync_big = config.local_onesync;
            config.local_onesync_extended_ids = false;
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
            if config.online && address.is_ipv4() && address.ip().is_loopback() {
                address.set_ip(std::net::Ipv4Addr::UNSPECIFIED.into());
            } else if !config.online && address.ip().is_unspecified() {
                crate::console::error!("Local mode limits wildcard endpoint {address} to loopback");
                address.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
            }
        }
    }
    config.startup_commands = replay;
    config.validate().context("invalid startup configuration")?;
    config.startup_catalog = catalog;
    Ok(())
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
            "sv_licensekey",
            "sv_licensekeytoken",
            "sv_playersToken",
            "sv_profileDataToken",
            "sv_tebexSecret",
            "steam_webApiKey",
            "rcon_password",
            VOICE_ADMIN_PASSWORD,
            "txAdmin-luaComToken",
        ]
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(name))
}

fn load_files(
    config: &ServerConfig,
    root: &Path,
    commands: &[Command],
) -> Result<(Files, Option<Box<StartupCatalog>>)> {
    fn exec_names(commands: &[Command]) -> impl Iterator<Item = &String> {
        commands.iter().filter_map(|command| match command {
            Command::Exec(name) => Some(name),
            Command::Action(_) | Command::License(_) | Command::Tebex(_) => None,
        })
    }

    let mut pending: VecDeque<_> = exec_names(commands).cloned().collect();
    let mut files = Files::new();
    let mut loaded = HashMap::<PathBuf, Rc<ConfigFile>>::new();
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
            catalog = Some(Box::new(StartupCatalog::discover(config)?));
        }
        let Some(path) = resolve_file(
            root,
            catalog.as_ref().map(|startup| &startup.catalog),
            &name,
        )?
        else {
            files.insert(name, None);
            continue;
        };
        let file = if let Some(file) = loaded.get(&path) {
            Rc::clone(file)
        } else {
            let file = Rc::new(load_file(path, &name, &mut bytes_remaining)?);
            pending.extend(exec_names(&file.commands).cloned());
            loaded.insert(file.path.clone(), Rc::clone(&file));
            file
        };
        files.insert(name, Some(file));
    }
    Ok((files, catalog))
}

fn resolve_file(
    root: &Path,
    catalog: Option<&ResourceCatalog>,
    name: &str,
) -> Result<Option<PathBuf>> {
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
    Ok(Some(path))
}

fn load_file(path: PathBuf, name: &str, bytes_remaining: &mut u64) -> Result<ConfigFile> {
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
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => {
            for line in bytes.split_mut(|byte| matches!(byte, b'\r' | b'\n')) {
                if std::str::from_utf8(line).is_err() {
                    line.fill(b' ');
                }
            }
            std::str::from_utf8(&bytes)?
        }
    };
    for command in split_commands(text) {
        let tokens = tokenize(command);
        if let Some((name, args)) = tokens.split_first() {
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            if let Some(command) = parse_command(name, &args, Some(command)) {
                commands.push(command);
            }
        }
        ensure!(
            commands.len() <= MAX_COMMANDS,
            "too many commands in config {name}"
        );
    }
    Ok(ConfigFile { path, commands })
}

fn expand<'a>(
    commands: &[Command],
    files: &'a Files,
    stack: &mut Vec<&'a Path>,
    remaining: &mut usize,
    replay: &mut Vec<StartupCommand>,
    config: &mut ServerConfig,
    license: &mut Option<&mut zeroize::Zeroizing<String>>,
) -> Result<()> {
    for command in commands {
        ensure!(*remaining > 0, "startup command limit exceeded");
        *remaining -= 1;
        match command {
            Command::Tebex(secret) => config.tebex.0 = secret.clone(),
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
                let mut nested = Vec::new();
                expand(
                    &file.commands,
                    files,
                    stack,
                    remaining,
                    &mut nested,
                    config,
                    license,
                )?;
                stack.pop();
                replay.push(StartupCommand::Exec(nested));
            }
        }
    }
    Ok(())
}

fn license_notice() -> StartupCommand {
    StartupCommand::Notice {
        message: "sv_licenseKey ignored: svadhesive is not active in Rust. No Cfx server license authentication, Adhesive anti-cheat or Asset Escrow verification.".into(),
        early: false,
    }
}

#[cfg(test)]
mod tests;
