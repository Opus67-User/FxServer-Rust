mod startup;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use startup::StartupCommand;

const MAX_CLIENTS: u16 = 2049;
const MAX_LEGACY_CLIENTS: u16 = 32;

pub(crate) const SERVER_INFO_CONVARS: [(&str, &str); 13] = [
    ("gamename", "gta5"),
    ("onesync_enabled", "true"),
    ("sv_defaultGameBuild", "3889"),
    ("sv_disableClientReplays", "false"),
    ("sv_enforceGameBuild", "3889"),
    ("sv_enforceSteamAuth", "false"),
    ("sv_enhancedHostSupport", "false"),
    ("sv_lan", "false"),
    ("sv_maxClients", "30"),
    ("sv_poolSizesIncrease", ""),
    ("sv_pureLevel", "0"),
    ("sv_replaceExeToSwitchBuilds", "false"),
    ("sv_scriptHookAllowed", "false"),
];

pub(crate) type SharedStartupState = Arc<RwLock<StartupState>>;

pub(crate) struct StartupState {
    convars: HashMap<Vec<u8>, Vec<u8>>,
    server_info: HashMap<Vec<u8>, Vec<u8>>,
}

impl StartupState {
    pub(crate) fn new(config: &ServerConfig) -> SharedStartupState {
        let convars = config
            .startup_convars()
            .into_iter()
            .map(|(name, value)| (name.into_bytes(), value.into_bytes()))
            .collect();
        let server_info = SERVER_INFO_CONVARS
            .into_iter()
            .map(|(name, _)| {
                (
                    name.as_bytes().to_ascii_lowercase(),
                    name.as_bytes().to_vec(),
                )
            })
            .collect();
        Arc::new(RwLock::new(Self {
            convars,
            server_info,
        }))
    }

    pub(crate) fn read(state: &SharedStartupState) -> RwLockReadGuard<'_, Self> {
        state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn write(state: &SharedStartupState) -> RwLockWriteGuard<'_, Self> {
        state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn convar(&self, name: &[u8]) -> Option<&[u8]> {
        let value = if name.iter().any(u8::is_ascii_uppercase) {
            self.convars.get(&name.to_ascii_lowercase())
        } else {
            self.convars.get(name)
        };
        value.map(Vec::as_slice)
    }

    pub(crate) fn set_convar(&mut self, name: &[u8], value: &[u8]) {
        let normalized = name.to_ascii_lowercase();
        let value = match normalized.as_slice() {
            b"sv_enhancedhostsupport" | b"sv_enforcesteamauth" | b"resources_usesystemchat" => {
                let boolean = console_bool(&String::from_utf8_lossy(value));
                boolean.to_string().into_bytes()
            }
            b"sv_maxclients" => {
                let Some(clients) = console_decimal(value) else {
                    return;
                };
                if !(1..=i32::from(MAX_CLIENTS)).contains(&clients) {
                    return;
                }
                clients.to_string().into_bytes()
            }
            _ => value.to_vec(),
        };
        self.convars.insert(normalized, value);
    }

    pub(crate) fn set_server_info(&mut self, name: &[u8], value: &[u8]) {
        let normalized = name.to_ascii_lowercase();
        self.set_convar(name, value);
        self.server_info
            .entry(normalized)
            .or_insert_with(|| name.to_vec());
    }

    pub(crate) fn server_info(&self) -> BTreeMap<String, String> {
        self.server_info
            .iter()
            .filter_map(|(normalized, name)| {
                self.convars.get(normalized).map(|value| {
                    (
                        String::from_utf8_lossy(name).into_owned(),
                        String::from_utf8_lossy(value).into_owned(),
                    )
                })
            })
            .collect()
    }

    pub(crate) fn text_convar(&self, name: &str) -> String {
        self.convar(name.as_bytes())
            .map(String::from_utf8_lossy)
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ServerConfig {
    pub(crate) bind: SocketAddr,
    pub(crate) local_game: bool,
    pub(crate) resources_dir: PathBuf,
    #[serde(skip)]
    pub(crate) server_root: PathBuf,
    pub(crate) start_resources: Vec<String>,
    #[serde(skip)]
    pub(crate) startup_commands: Vec<StartupCommand>,
    pub(crate) resource_write_permissions: BTreeMap<String, Vec<String>>,
    hostname: String,
    gametype: Option<String>,
    mapname: Option<String>,
    max_clients: Option<u16>,
    convars: BTreeMap<String, String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 30120)),
            local_game: false,
            hostname: String::from("default FXServer"),
            gametype: None,
            mapname: None,
            max_clients: None,
            resources_dir: PathBuf::from("resources"),
            server_root: PathBuf::from("."),
            start_resources: Vec::new(),
            startup_commands: Vec::new(),
            resource_write_permissions: BTreeMap::new(),
            convars: BTreeMap::new(),
        }
    }
}

impl ServerConfig {
    pub(crate) fn load_args(args: &[OsString]) -> Result<Self> {
        let Some((first, rest)) = args.split_first() else {
            return Self::load(Path::new("server.toml"));
        };
        if first.to_str().is_some_and(|text| text.starts_with('+')) {
            let root = std::env::current_dir()
                .context("cannot read the working directory")?
                .canonicalize()
                .context("cannot resolve the working directory")?;
            let mut config = Self {
                server_root: root.clone(),
                resources_dir: root.join("resources"),
                ..Self::default()
            };
            startup::configure(&mut config, args, &root)?;
            return Ok(config);
        }

        let mut config = Self::load(Path::new(first))?;
        if !rest.is_empty() {
            let root = std::env::current_dir().context("cannot read the working directory")?;
            startup::configure(&mut config, rest, &root)?;
        }
        Ok(config)
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration {}", path.display()))?;
        let mut config: Self = toml::from_str(&contents)
            .with_context(|| format!("cannot parse configuration {}", path.display()))?;
        config
            .validate()
            .with_context(|| format!("invalid configuration {}", path.display()))?;

        let directory = path
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        config.server_root = directory
            .canonicalize()
            .with_context(|| format!("cannot resolve server directory {}", directory.display()))?;

        if config.resources_dir.is_relative() {
            config.resources_dir = directory.join(&config.resources_dir);
        }

        Ok(config)
    }

    pub(crate) fn startup_convars(&self) -> HashMap<String, String> {
        let mut variables: HashMap<_, _> = SERVER_INFO_CONVARS
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
            .collect();
        variables.extend(
            self.convars
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value.clone())),
        );
        variables.insert("sv_hostname".into(), self.hostname.clone());
        variables.insert("sv_maxclients".into(), self.max_clients().to_string());
        for (name, value) in [("gametype", &self.gametype), ("mapname", &self.mapname)] {
            if let Some(value) = value {
                variables.insert(name.into(), value.clone());
            }
        }
        if self.local_game {
            for (name, value) in [
                ("sv_lan", "true"),
                ("onesync_enabled", "false"),
                ("sv_purelevel", "0"),
                ("sv_scripthookallowed", "false"),
                ("sv_enforcesteamauth", "false"),
                ("sv_enhancedhostsupport", "false"),
            ] {
                variables.insert(name.into(), value.into());
            }
        }
        let value = console_bool(&variables["sv_enforcesteamauth"]);
        variables.insert("sv_enforcesteamauth".into(), value.to_string());
        variables.insert(
            "resources_usesystemchat".into(),
            self.use_system_chat().to_string(),
        );
        variables
    }

    pub(crate) fn max_clients(&self) -> u16 {
        self.max_clients
            .unwrap_or(if self.local_game { 1 } else { 30 })
    }

    pub(crate) fn use_system_chat(&self) -> bool {
        self.convars
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("resources_useSystemChat"))
            .is_none_or(|(_, value)| console_bool(value))
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            !self.local_game || self.bind.ip().to_canonical().is_loopback(),
            "local_game requires a loopback bind address"
        );
        ensure!(
            (1..=MAX_CLIENTS).contains(&self.max_clients()),
            "max_clients must be between 1 and {MAX_CLIENTS}"
        );
        ensure!(
            !self.local_game || self.max_clients() <= MAX_LEGACY_CLIENTS,
            "local_game max_clients must be at most {MAX_LEGACY_CLIENTS}"
        );
        ensure!(
            !self.resources_dir.to_string_lossy().trim().is_empty(),
            "resources_dir cannot be blank"
        );

        let mut names = HashSet::new();
        for name in self.convars.keys() {
            ensure!(
                !name.contains('\0'),
                "convar name {name:?} contains a NUL byte"
            );
            ensure!(
                names.insert(name.to_ascii_lowercase()),
                "duplicate convar {name:?}: names are case-insensitive"
            );
        }

        Ok(())
    }
}

fn console_bool(value: &str) -> bool {
    let value = value.split('\0').next().unwrap_or_default();
    if value.eq_ignore_ascii_case("true") {
        return true;
    }

    let value = value.trim_start_matches(|ch| matches!(ch, '\x09'..='\x0d' | ' '));
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    unsigned[..digits]
        .parse::<u64>()
        .is_ok_and(|value| value != 0)
}

pub(crate) fn console_decimal(value: &[u8]) -> Option<i32> {
    let start = value
        .iter()
        .position(|byte| !matches!(byte, b'\x09'..=b'\x0d' | b' '))?;
    let value = &value[start..];
    let sign = usize::from(matches!(value.first(), Some(b'+' | b'-')));
    let digits = value[sign..]
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .count();
    std::str::from_utf8(&value[..sign + digits])
        .ok()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_resources_relative_to_the_configuration() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("server.toml");
        fs::write(&path, "bind = '127.0.0.1:0'\nresources_dir = 'content'")?;

        let config = ServerConfig::load(&path)?;

        assert_eq!(config.bind.port(), 0);
        assert_eq!(config.resources_dir, directory.path().join("content"));
        assert_eq!(config.hostname, "default FXServer");
        assert_eq!(config.max_clients(), 30);
        let convars = config.startup_convars();
        assert!(!convars.contains_key("gametype"));
        assert!(!convars.contains_key("mapname"));
        Ok(())
    }

    #[test]
    fn rejects_invalid_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("server.toml");

        for (contents, field) in [
            (
                "local_game = true\nbind = '0.0.0.0:30120'",
                "local_game requires a loopback bind address",
            ),
            (
                "local_game = true\nmax_clients = 33",
                "local_game max_clients must be at most",
            ),
            ("max_clients = 0", "max_clients"),
            ("max_clients = 2050", "max_clients"),
            ("resources_dir = ''", "resources_dir"),
            ("max_clents = 32", "max_clents"),
            ("[convars]\nfoo = 32", "expected a string"),
            ("[convars]\nTest = 'one'\ntest = 'two'", "duplicate convar"),
        ] {
            fs::write(&path, contents)?;
            let error = ServerConfig::load(&path).expect_err("invalid configuration should fail");
            assert!(format!("{error:#}").contains(field), "{error:#}");
        }

        Ok(())
    }
}
