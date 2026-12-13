mod file_servers;
mod startup;
pub(crate) use file_servers::FileServers;
pub(crate) use startup::{ConsoleInput, ResourceCommand, StartupCommand, private_convar};

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    fs,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub(crate) const POOL_SIZES: &str = "sv_poolSizesIncrease";
const MAX_CLIENTS: u16 = 2049;
const MAX_LEGACY_CLIENTS: u16 = 32;
pub(crate) const MAX_LOCAL_ONESYNC_CLIENTS: u16 = 55;
pub(crate) const MAX_BIG_CLIENTS: u16 = 2048;
const PROXY_IP_RANGES: &str = "sv_proxyipranges";
const DEFAULT_PROXY_IP_RANGES: &str = "10.0.0.0/8 127.0.0.0/8 192.168.0.0/16 172.16.0.0/12";
const ENTITY_LOCKDOWN: &str = "sv_entitylockdown";
const REQUEST_PARANOIA: &str = "sv_requestparanoia";
const TCP_CONNECTION_LIMIT: &str = "net_tcpconnlimit";
const FILE_SERVER_PROXY_ONLY: &str = "sv_httpfileserverproxyonly";
const CLIENT_ENDPOINTS: &str = "sv_endpoints";
const MAX_CLIENT_ENDPOINT_REQUEST_SIZE: &str = "sv_maxclientendpointrequestsize";
pub(crate) const DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE: i32 = 100 * 1024;
const LATENT_PENDING: &str = "sv_neteventreassemblymaxpendingevents";
const LATENT_UNLIMITED: &str = "sv_neteventreassemblyunlimitedpendingevents";
pub(crate) const DEFAULT_LATENT_PENDING: usize = 100;
const LATENT_EVENTS_ENABLED: &str = "sv_enableneteventreassembly";
const ONESYNC_REPLICATION_CONVARS: [(&str, bool); 5] = [
    ("onesync_automaticresend", false),
    ("onesync_distanceculling", true),
    ("onesync_distancecullvehicles", false),
    ("onesync_radiusfrequency", true),
    ("onesync_forcemigration", true),
];
const AUTH_MIN_TRUST: &str = "sv_authmintrust";
const AUTH_MAX_VARIANCE: &str = "sv_authmaxvariance";
const AUTH_THRESHOLDS: [(&str, i32); 2] = [(AUTH_MIN_TRUST, 1), (AUTH_MAX_VARIANCE, 5)];
const GAME_EVENT_CONVARS: [(&str, bool); 3] = [
    ("sv_enablenetworkedsounds", true),
    ("sv_enablenetworkedphoneexplosions", false),
    ("sv_enablenetworkedscriptentitystates", true),
];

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
    (POOL_SIZES, ""),
    ("sv_pureLevel", "0"),
    ("sv_replaceExeToSwitchBuilds", "false"),
    ("sv_scriptHookAllowed", "false"),
];

pub(crate) type SharedStartupState = Arc<RwLock<StartupState>>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EntityLockdown {
    #[default]
    Inactive,
    Strict,
    Relaxed,
    NoDummy,
}

impl EntityLockdown {
    pub(crate) fn from_bucket_mode(value: &[u8]) -> Option<Self> {
        match value {
            b"inactive" => Some(Self::Inactive),
            b"strict" => Some(Self::Strict),
            b"relaxed" => Some(Self::Relaxed),
            b"no_dummy" => Some(Self::NoDummy),
            _ => None,
        }
    }

    fn from_convar(value: &[u8]) -> Option<Self> {
        let value = value.split(|&byte| byte == 0).next()?.to_ascii_lowercase();
        match value.as_slice() {
            b"false" | b"off" => Some(Self::Inactive),
            value => Self::from_bucket_mode(value),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Strict => "strict",
            Self::Relaxed => "relaxed",
            Self::NoDummy => "no_dummy",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ConvarMode {
    Plain,
    ServerInfo,
    Replicated,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlayersToken(Option<[u8; 32]>);

impl std::fmt::Debug for PlayersToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PlayersToken")
    }
}

impl PlayersToken {
    pub(crate) fn new(token: &str) -> Self {
        Self((!token.is_empty()).then(|| Sha256::digest(token.as_bytes()).into()))
    }

    pub(crate) fn enabled(self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn matches(self, token: &str) -> bool {
        self.0.is_some_and(|expected| {
            !token.is_empty() && bool::from(expected.ct_eq(Sha256::digest(token).as_slice()))
        })
    }
}

pub(crate) struct StartupState {
    pub(crate) escrow: Option<crate::escrow::Service>,
    convars: HashMap<Vec<u8>, Vec<u8>>,
    convar_names: HashMap<Vec<u8>, Vec<u8>>,
    server_info: HashMap<Vec<u8>, Vec<u8>>,
    status_revision: u64,
    pub(crate) local_builtin_resources: bool,
    pub(crate) server_icon: Option<String>,
    pub(crate) listing_refresh: tokio::sync::watch::Sender<()>,
    replicated: HashSet<Vec<u8>>,
    replication_revision: u64,
    convar_readers: HashMap<Vec<u8>, HashSet<String>>,
    players_token: PlayersToken,
    pub(crate) rcon_password: PlayersToken,
    pub(crate) perf_credentials: crate::metrics::Credentials,
    pub(crate) metrics: crate::metrics::Metrics,
    profile_token: PlayersToken,
    pub(crate) profiler: crate::profiler::Profiler,
    pub(crate) server_root: PathBuf,
    pub(crate) file_servers: FileServers,
    blocked_game_events: HashSet<u32>,
}

impl StartupState {
    pub(crate) fn new(config: &ServerConfig) -> SharedStartupState {
        let convars: HashMap<_, _> = config
            .startup_convars()
            .into_iter()
            .filter(|(name, value)| {
                !private_convar(name)
                    || (name == "mysql_connection_string"
                        && value
                            .strip_prefix("mysql://127.0.0.1/")
                            .is_some_and(|schema| {
                                !schema.is_empty()
                                    && schema
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            }))
            })
            .map(|(name, value)| (name.into_bytes(), value.into_bytes()))
            .collect();
        let server_info: HashMap<_, _> = SERVER_INFO_CONVARS
            .into_iter()
            .map(|(name, _)| {
                (
                    name.as_bytes().to_ascii_lowercase(),
                    name.as_bytes().to_vec(),
                )
            })
            .collect();
        let mut convar_names = server_info.clone();
        for name in config.convars.keys() {
            convar_names
                .entry(name.as_bytes().to_ascii_lowercase())
                .or_insert_with(|| name.as_bytes().to_vec());
        }
        Arc::new(RwLock::new(Self {
            escrow: config.escrow.clone(),
            convars,
            convar_names,
            server_info,
            status_revision: 0,
            local_builtin_resources: config.local_builtin_resources,
            server_icon: None,
            listing_refresh: tokio::sync::watch::channel(()).0,
            replicated: HashSet::new(),
            replication_revision: 0,
            convar_readers: HashMap::new(),
            players_token: config.players_token,
            rcon_password: config.rcon_password,
            perf_credentials: crate::metrics::Credentials::from_convars(&config.convars),
            metrics: crate::metrics::Metrics::default(),
            profile_token: config.profile_token,
            profiler: crate::profiler::Profiler::default(),
            server_root: config.server_root.clone(),
            file_servers: FileServers::default(),
            blocked_game_events: HashSet::new(),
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

    pub(crate) fn set_game_event_blocked(&mut self, name: &str, blocked: bool) {
        let hash = crate::hash::rage_hash(name.bytes().map(|byte| byte.to_ascii_uppercase()));
        if blocked {
            self.blocked_game_events.insert(hash);
        } else {
            self.blocked_game_events.remove(&hash);
        }
    }

    pub(crate) fn game_event_blocked(&self, name: &str) -> bool {
        !self.blocked_game_events.is_empty()
            && self
                .blocked_game_events
                .contains(&crate::hash::rage_hash(name.bytes()))
    }

    pub(crate) fn latent_pending_limit(&self) -> usize {
        if self.convar(LATENT_UNLIMITED.as_bytes()) == Some(b"true") {
            return usize::MAX;
        }
        self.convar(LATENT_PENDING.as_bytes())
            .and_then(latent_pending_count)
            .unwrap_or(DEFAULT_LATENT_PENDING)
    }

    pub(crate) fn latent_events_enabled(&self) -> bool {
        self.convar(LATENT_EVENTS_ENABLED.as_bytes()) == Some(b"true")
    }

    pub(crate) fn entity_lockdown(&self) -> EntityLockdown {
        self.convar(ENTITY_LOCKDOWN.as_bytes())
            .and_then(EntityLockdown::from_bucket_mode)
            .unwrap_or_default()
    }

    pub(crate) fn request_paranoia(&self) -> i32 {
        self.convar(REQUEST_PARANOIA.as_bytes())
            .and_then(console_decimal)
            .unwrap_or_default()
    }

    pub(crate) fn client_endpoints(&self) -> &[u8] {
        self.convar(CLIENT_ENDPOINTS.as_bytes()).unwrap_or_default()
    }

    pub(crate) fn max_client_endpoint_request_size(&self) -> usize {
        self.convar(MAX_CLIENT_ENDPOINT_REQUEST_SIZE.as_bytes())
            .and_then(console_decimal)
            .unwrap_or(DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE) as usize
    }

    pub(crate) fn auth_thresholds(&self) -> (i32, i32) {
        let [min_trust, max_variance] = AUTH_THRESHOLDS.map(|(name, default)| {
            self.convar(name.as_bytes())
                .and_then(auth_threshold)
                .unwrap_or(default)
        });
        (min_trust, max_variance)
    }

    pub(crate) fn is_status_proxy(&self, address: IpAddr) -> bool {
        let ranges = self.convar(PROXY_IP_RANGES.as_bytes()).unwrap_or_default();
        String::from_utf8_lossy(ranges)
            .split_ascii_whitespace()
            .any(|range| subnet_contains(range, address))
    }

    pub(crate) fn tcp_connection_limit(&self) -> usize {
        let value = self
            .convar(TCP_CONNECTION_LIMIT.as_bytes())
            .and_then(console_decimal)
            .unwrap_or(16);
        usize::try_from(value).unwrap_or_default()
    }

    pub(crate) fn file_server_proxy_only(&self) -> bool {
        self.convar(FILE_SERVER_PROXY_ONLY.as_bytes()) == Some(b"true")
    }

    pub(crate) fn set_convar(&mut self, name: &[u8], value: &[u8]) -> Option<Vec<u8>> {
        let normalized = name.to_ascii_lowercase();
        let value = match normalized.as_slice() {
            b"sv_lan" if self.escrow.is_some() => b"false".to_vec(),
            b"sv_scripthookallowed"
            | b"sv_enhancedhostsupport"
            | b"sv_enforcesteamauth"
            | b"sv_lan"
            | b"sv_statebagstrictmode"
            | b"sv_httpfileserverproxyonly"
            | b"resources_usesystemchat"
            | b"sv_neteventreassemblyunlimitedpendingevents"
            | b"sv_enableneteventreassembly"
            | b"sv_enablenetworkedsounds"
            | b"sv_enablenetworkedphoneexplosions"
            | b"sv_enablenetworkedscriptentitystates"
            | b"onesync_distanceculling"
            | b"onesync_distancecullvehicles"
            | b"onesync_radiusfrequency"
            | b"onesync_automaticresend"
            | b"onesync_forcemigration" => {
                let boolean = console_bool(&String::from_utf8_lossy(value));
                boolean.to_string().into_bytes()
            }
            b"sv_purelevel" | b"sv_maxclientendpointrequestsize" => {
                console_decimal(value)?.to_string().into_bytes()
            }
            b"sv_entitylockdown" => EntityLockdown::from_convar(value)?.as_str().into(),
            name if name == AUTH_MIN_TRUST.as_bytes() || name == AUTH_MAX_VARIANCE.as_bytes() => {
                auth_threshold(value)?.to_string().into_bytes()
            }
            b"sv_requestparanoia" => request_paranoia_setting(value)?.to_string().into_bytes(),
            name if name == LATENT_PENDING.as_bytes() => {
                latent_pending_count(value)?.to_string().into_bytes()
            }
            b"sv_maxclients" => {
                let clients = console_decimal(value)?;
                if !(1..=i32::from(MAX_CLIENTS)).contains(&clients) {
                    return None;
                }
                clients.to_string().into_bytes()
            }
            _ => value.to_vec(),
        };
        if self.convars.get(&normalized) == Some(&value) {
            return None;
        }
        self.convars.insert(normalized.clone(), value);
        if self.server_info.contains_key(&normalized)
            || matches!(
                normalized.as_slice(),
                b"sv_hostname"
                    | b"gametype"
                    | b"mapname"
                    | b"sv_enablegetstatus"
                    | b"sv_returnclientslistingetstatus"
            )
        {
            self.status_revision += 1;
        }
        if self.replicated.contains(&normalized) {
            self.replication_revision += 1;
        }
        let name = self
            .convar_names
            .entry(normalized)
            .or_insert_with(|| name.to_vec());
        Some(name.clone())
    }

    pub(crate) fn set_server_info(&mut self, name: &[u8], value: &[u8]) -> Option<Vec<u8>> {
        let normalized = name.to_ascii_lowercase();
        let changed = self.set_convar(name, value);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.server_info.entry(normalized)
        {
            entry.insert(name.to_vec());
            self.status_revision += 1;
        }
        changed
    }

    pub(crate) fn publish_server_icon(&mut self, encoded: String) {
        self.set_convar(b"sv_icon", encoded.as_bytes());
        if self.server_icon.as_ref() != Some(&encoded) {
            self.server_icon = Some(encoded);
            self.status_revision += 1;
        }
    }

    pub(crate) fn status_revision(&self) -> u64 {
        self.status_revision
    }

    pub(crate) fn set_players_token(&mut self, token: PlayersToken) {
        self.players_token = token;
    }

    pub(crate) fn authorizes_players_view(&self, token: &str) -> bool {
        self.players_token.matches(token)
    }

    pub(crate) fn set_profile_token(&mut self, token: PlayersToken) {
        self.profile_token = token;
    }

    pub(crate) fn authorizes_profile_view(&self, token: Option<&str>) -> bool {
        self.profile_token.0.is_none()
            || token.is_some_and(|token| self.profile_token.matches(token))
    }

    pub(crate) fn update_convar(
        &mut self,
        name: &[u8],
        value: &[u8],
        mode: ConvarMode,
    ) -> Option<Vec<u8>> {
        if name.eq_ignore_ascii_case(POOL_SIZES.as_bytes()) {
            eprintln!("'{POOL_SIZES}' is an internal ConVar and cannot be changed.");
            return None;
        }
        if std::str::from_utf8(name).is_ok_and(private_convar) {
            return None;
        }
        match mode {
            ConvarMode::Plain => self.set_convar(name, value),
            ConvarMode::ServerInfo => self.set_server_info(name, value),
            ConvarMode::Replicated => {
                let changed = self.set_convar(name, value);
                let normalized = name.to_ascii_lowercase();
                if self.convars.contains_key(&normalized) && self.replicated.insert(normalized) {
                    self.replication_revision += 1;
                }
                changed
            }
        }
    }

    pub(crate) fn replication_revision(&self) -> u64 {
        self.replication_revision
    }

    pub(crate) fn replicated_convars(&self) -> BTreeMap<String, String> {
        self.replicated
            .iter()
            .filter_map(|key| {
                let name = std::str::from_utf8(self.convar_names.get(key)?).ok()?;
                let value = std::str::from_utf8(self.convars.get(key)?).ok()?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect()
    }

    pub(crate) fn grant_convar_read(&mut self, resource: &str, name: &[u8]) {
        self.convar_readers
            .entry(name.to_ascii_lowercase())
            .or_default()
            .insert(resource.to_owned());
    }

    pub(crate) fn can_read_convar(&self, resource: Option<&str>, name: &[u8]) -> bool {
        if self.convar_readers.is_empty() {
            return true;
        }
        let readers = if name.iter().any(u8::is_ascii_uppercase) {
            self.convar_readers.get(&name.to_ascii_lowercase())
        } else {
            self.convar_readers.get(name)
        };
        readers.is_none_or(|readers| resource.is_some_and(|resource| readers.contains(resource)))
    }

    pub(crate) fn script_convar(&self, resource: &str, name: &[u8]) -> Option<&[u8]> {
        self.can_read_convar(Some(resource), name)
            .then(|| self.convar(name))
            .flatten()
    }

    pub(crate) fn server_info(&self) -> BTreeMap<String, String> {
        let mut info: BTreeMap<_, _> = self
            .server_info
            .iter()
            .filter_map(|(normalized, name)| {
                self.convars.get(normalized).map(|value| {
                    (
                        String::from_utf8_lossy(name).into_owned(),
                        String::from_utf8_lossy(value).into_owned(),
                    )
                })
            })
            .collect();
        if let Some(service) = &self.escrow {
            info.extend(service.public_info.clone());
        }
        info
    }

    pub(crate) fn text_convar(&self, name: &str) -> String {
        self.convar(name.as_bytes())
            .map(String::from_utf8_lossy)
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustedBuild {
    pub(crate) directory: PathBuf,
    pub(crate) system_resources: PathBuf,
    pub(crate) configs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ManagedConfig {
    pub(crate) host: PathBuf,
    pub(crate) assemblies: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) dependencies: BTreeMap<String, BTreeMap<String, String>>,
}

pub(crate) const OXMYSQL_HASH: &str =
    "510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c";

#[derive(Clone, Default)]
pub(crate) struct DatabaseUrl(pub(crate) Option<String>);

impl std::fmt::Debug for DatabaseUrl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DatabaseUrl")
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ServerConfig {
    #[serde(skip)]
    pub(crate) escrow: Option<crate::escrow::Service>,
    #[cfg(windows)]
    #[serde(skip)]
    pub(crate) fxdk_pipe: Option<String>,
    pub(crate) bind: SocketAddr,
    pub(crate) tcp_endpoints: Vec<SocketAddr>,
    pub(crate) udp_endpoints: Vec<SocketAddr>,
    #[serde(skip)]
    players_token: PlayersToken,
    #[serde(skip)]
    rcon_password: PlayersToken,
    #[serde(skip)]
    profile_token: PlayersToken,
    pub(crate) local_game: bool,
    pub(crate) escrow_lua_resources: HashSet<String>,
    pub(crate) local_builtin_resources: bool,
    pub(crate) local_voice: bool,
    pub(crate) local_onesync: bool,
    pub(crate) local_onesync_population: bool,
    local_onesync_big: bool,
    local_onesync_extended_ids: bool,
    pub(crate) onesync_dictionary: Option<PathBuf>,
    pub(crate) resources_dir: PathBuf,
    pub(crate) system_resources_dir: Option<PathBuf>,
    pub(crate) managed: Option<ManagedConfig>,
    pub(crate) trusted_builds: BTreeMap<String, TrustedBuild>,
    pub(crate) watchdog: WatchdogSettings,
    #[serde(skip)]
    pub(crate) server_root: PathBuf,
    pub(crate) json_decode_bytes: BTreeMap<String, usize>,
    #[serde(skip)]
    pub(crate) database_url: DatabaseUrl,
    #[serde(skip)]
    portable: bool,
    #[serde(skip)]
    pub(crate) txadmin: Option<crate::scripting::txadmin::Intercom>,
    pub(crate) local_oxmysql: bool,
    pub(crate) node_executable: Option<PathBuf>,
    pub(crate) node_versions: BTreeMap<String, PathBuf>,
    pub(crate) node_module_sha256: BTreeMap<String, String>,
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

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WatchdogSettings {
    pub(crate) warn_after_ms: u32,
    pub(crate) shutdown_after_ms: u32,
}

impl Default for WatchdogSettings {
    fn default() -> Self {
        Self {
            warn_after_ms: 45_000,
            shutdown_after_ms: 300_000,
        }
    }
}

impl WatchdogSettings {
    fn validate(self) -> Result<()> {
        ensure!(
            self.warn_after_ms > 0,
            "watchdog.warn_after_ms must be positive"
        );
        ensure!(
            self.shutdown_after_ms == 0 || self.shutdown_after_ms > self.warn_after_ms,
            "watchdog.shutdown_after_ms must exceed warn_after_ms or be zero"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct OneSyncSettings {
    pub(crate) big: bool,
    pub(crate) population: bool,
    pub(crate) extended_ids: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            escrow: None,
            #[cfg(windows)]
            fxdk_pipe: None,
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 30120)),
            tcp_endpoints: Vec::new(),
            udp_endpoints: Vec::new(),
            players_token: PlayersToken(None),
            rcon_password: PlayersToken::default(),
            profile_token: PlayersToken::default(),
            local_game: false,
            escrow_lua_resources: HashSet::new(),
            local_builtin_resources: true,
            local_voice: false,
            local_onesync: false,
            local_onesync_population: false,
            local_onesync_big: false,
            local_onesync_extended_ids: false,
            onesync_dictionary: None,
            hostname: String::from("default FXServer"),
            gametype: None,
            mapname: None,
            max_clients: None,
            resources_dir: PathBuf::from("resources"),
            system_resources_dir: None,
            managed: None,
            trusted_builds: BTreeMap::new(),
            watchdog: Default::default(),
            server_root: PathBuf::from("."),
            json_decode_bytes: BTreeMap::new(),
            database_url: DatabaseUrl::default(),
            portable: false,
            txadmin: None,
            local_oxmysql: false,
            node_executable: None,
            node_versions: BTreeMap::new(),
            node_module_sha256: BTreeMap::new(),
            start_resources: Vec::new(),
            startup_commands: Vec::new(),
            resource_write_permissions: BTreeMap::new(),
            convars: BTreeMap::new(),
        }
    }
}

impl ServerConfig {
    pub(crate) fn load_args(args: &[OsString], package: Option<&Path>) -> Result<Self> {
        Self::load_startup(args, package, None)
    }

    pub(crate) fn load_startup(
        args: &[OsString],
        package: Option<&Path>,
        license: Option<&mut zeroize::Zeroizing<String>>,
    ) -> Result<Self> {
        let Some((first, rest)) = args.split_first() else {
            return Self::load(Path::new("server.toml"));
        };
        if first.to_str().is_some_and(|text| text.starts_with('+')) {
            let root = std::env::current_dir()
                .context("cannot read the working directory")?
                .canonicalize()
                .context("cannot resolve the working directory")?;
            let toml = root.join("server.toml");
            let tx_child = args.windows(3).any(|args| {
                args[0] == "+set" && args[1] == "txAdminServerMode" && args[2] == "true"
            });
            let from_toml =
                (tx_child || package.is_some() || license.is_some()) && toml.try_exists()?;
            let mut config = if from_toml {
                Self::load(&toml)?
            } else {
                Self {
                    server_root: root.clone(),
                    resources_dir: root.join("resources"),
                    local_game: license.is_some(),
                    ..Self::default()
                }
            };
            if let Some(package) = package {
                config.portable_profile(package, !from_toml, tx_child);
            }
            startup::configure_with_license(&mut config, args, &root, license)?;
            return Ok(config);
        }

        let mut config = Self::load(Path::new(first))?;
        if let Some(package) = package {
            config.portable_profile(package, false, false);
            config.validate()?;
        }
        if !rest.is_empty() {
            let root = std::env::current_dir().context("cannot read the working directory")?;
            startup::configure_with_license(&mut config, rest, &root, license)?;
        }
        Ok(config)
    }

    fn portable_profile(&mut self, package: &Path, external: bool, dashboard: bool) {
        self.node_executable
            .get_or_insert_with(|| package.join("node.exe"));
        self.portable = true;
        let dashboard_root = package.join("txRuntime/rust-resources");
        let system = if dashboard && dashboard_root.is_dir() {
            dashboard_root
        } else {
            package.join("system_resources")
        };
        if system.is_dir() && self.system_resources_dir.is_none() {
            self.system_resources_dir = Some(system);
        }
        if (external || dashboard) && !self.start_resources.iter().any(|name| name == "monitor") {
            self.start_resources.insert(0, "monitor".into());
        }
        self.json_decode_bytes
            .entry("es_extended".into())
            .or_insert(1_300_000);
        if external {
            self.local_game = true;
            self.local_onesync = true;
            self.local_onesync_population = true;
            self.local_voice = true;
            self.local_builtin_resources = false;
            self.onesync_dictionary = Some(package.join("onesync-dictionary.bin"));
            self.max_clients = Some(32);
        }
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration {}", path.display()))?;
        let mut config: Self = toml::from_str(&contents)
            .with_context(|| format!("cannot parse configuration {}", path.display()))?;
        config.convars.retain(|name, value| {
            if name.eq_ignore_ascii_case("sv_playersToken") {
                config.players_token = PlayersToken::new(value);
                false
            } else if name.eq_ignore_ascii_case("rcon_password") {
                config.rcon_password = PlayersToken::new(value);
                false
            } else if name.eq_ignore_ascii_case("sv_profileDataToken") {
                config.profile_token = PlayersToken::new(value);
                false
            } else {
                true
            }
        });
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

        if let Some(path) = config.system_resources_dir.as_mut()
            && path.is_relative()
        {
            *path = directory.join(&*path);
        }

        if let Some(path) = config.onesync_dictionary.as_mut()
            && path.is_relative()
        {
            *path = directory.join(&*path);
        }

        Ok(config)
    }

    pub(crate) fn startup_convars(&self) -> HashMap<String, String> {
        let mut variables: HashMap<_, _> = SERVER_INFO_CONVARS
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
            .collect();
        if self.local_game {
            variables.insert("sv_lan".into(), "true".into());
        }
        variables.extend(
            self.convars
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value.clone())),
        );
        variables.insert(POOL_SIZES.to_ascii_lowercase(), String::new());
        variables.entry("sv_icon".into()).or_default();
        variables.entry(CLIENT_ENDPOINTS.into()).or_default();
        let request_size = variables
            .entry(MAX_CLIENT_ENDPOINT_REQUEST_SIZE.into())
            .or_default();
        *request_size = console_decimal(request_size.as_bytes())
            .unwrap_or(DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE)
            .to_string();
        variables.insert("sv_hostname".into(), self.hostname.clone());
        if self.escrow.is_some() {
            variables.insert("sv_lan".into(), "false".into());
        }
        variables.insert("sv_maxclients".into(), self.max_clients().to_string());
        for (name, value) in [("gametype", &self.gametype), ("mapname", &self.mapname)] {
            if let Some(value) = value {
                variables.insert(name.into(), value.clone());
            }
        }
        if self.local_game {
            let mode = if self.local_onesync_big {
                "on"
            } else if self.local_onesync {
                "legacy"
            } else {
                "off"
            };
            variables.insert("onesync".into(), mode.into());
            variables.insert("onesync_enabled".into(), self.local_onesync.to_string());
            variables.insert("onesync_big".into(), self.local_onesync_big.to_string());
        }
        if self.local_onesync {
            variables.insert(
                "onesync_population".into(),
                self.local_onesync_population.to_string(),
            );
        }
        for name in [
            "sv_enhancedhostsupport",
            "sv_scripthookallowed",
            "sv_enforcesteamauth",
            "sv_lan",
        ] {
            let value = console_bool(&variables[name]);
            variables.insert(name.into(), value.to_string());
        }
        let pure = console_decimal(variables["sv_purelevel"].as_bytes()).unwrap_or_default();
        variables.insert("sv_purelevel".into(), pure.to_string());
        for (name, default) in AUTH_THRESHOLDS {
            let value = variables
                .get(name)
                .and_then(|value| auth_threshold(value.as_bytes()))
                .unwrap_or(default);
            variables.insert(name.into(), value.to_string());
        }
        variables
            .entry(PROXY_IP_RANGES.into())
            .or_insert_with(|| DEFAULT_PROXY_IP_RANGES.into());
        let proxy_only = variables.entry(FILE_SERVER_PROXY_ONLY.into()).or_default();
        *proxy_only = console_bool(proxy_only).to_string();
        let lockdown = variables.entry(ENTITY_LOCKDOWN.into()).or_default();
        *lockdown = EntityLockdown::from_convar(lockdown.as_bytes())
            .unwrap_or_default()
            .as_str()
            .into();
        let paranoia = variables.entry(REQUEST_PARANOIA.into()).or_default();
        *paranoia = request_paranoia_setting(paranoia.as_bytes())
            .unwrap_or_default()
            .to_string();
        let strict = variables
            .get("sv_statebagstrictmode")
            .is_some_and(|value| console_bool(value));
        variables.insert("sv_statebagstrictmode".into(), strict.to_string());
        let pending = variables.entry(LATENT_PENDING.into()).or_default();
        *pending = latent_pending_count(pending.as_bytes())
            .unwrap_or(DEFAULT_LATENT_PENDING)
            .to_string();
        let unlimited = variables.entry(LATENT_UNLIMITED.into()).or_default();
        *unlimited = console_bool(unlimited).to_string();
        let latent_events = variables
            .entry(LATENT_EVENTS_ENABLED.into())
            .or_insert_with(|| "true".into());
        *latent_events = console_bool(latent_events).to_string();
        for (name, default) in GAME_EVENT_CONVARS
            .into_iter()
            .chain(ONESYNC_REPLICATION_CONVARS)
        {
            let value = variables
                .entry(name.to_owned())
                .or_insert_with(|| default.to_string());
            *value = console_bool(value).to_string();
        }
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

    pub(crate) fn onesync_settings(&self) -> Option<OneSyncSettings> {
        self.local_onesync.then_some(OneSyncSettings {
            big: self.local_onesync_big,
            population: self.local_onesync_population,
            extended_ids: self.local_onesync_extended_ids,
        })
    }

    pub(crate) fn use_system_chat(&self) -> bool {
        self.convars
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("resources_useSystemChat"))
            .is_none_or(|(_, value)| console_bool(value))
    }

    fn validate(&self) -> Result<()> {
        if let Some(managed) = &self.managed {
            ensure!(cfg!(windows), "the classic managed host requires Windows");
            ensure!(
                managed.host.is_absolute() && managed.host.is_file(),
                "managed.host must be an absolute path to a file"
            );
            for (resource, hash) in &managed.assemblies {
                ensure!(
                    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid managed SHA-256 for {resource}"
                );
            }
            for (resource, dependencies) in &managed.dependencies {
                ensure!(
                    managed.assemblies.contains_key(resource) && dependencies.len() <= 16,
                    "invalid managed dependency set for {resource}"
                );
                for (file, hash) in dependencies {
                    let stem = file.strip_suffix(".dll").unwrap_or_default();
                    ensure!(
                        !stem.is_empty()
                            && !stem.starts_with('.')
                            && !stem.ends_with('.')
                            && stem
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                            && !stem.eq_ignore_ascii_case("CitizenFX.Core.Server")
                            && !stem.eq_ignore_ascii_case("Host")
                            && hash.len() == 64
                            && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                        "invalid managed dependency {file} for {resource}"
                    );
                }
            }
        }
        for (resource, bytes) in &self.json_decode_bytes {
            ensure!(
                (1..=2_097_152).contains(bytes),
                "json_decode_bytes must be between 1 and 2097152 for {resource:?}"
            );
        }
        if let Some(path) = &self.node_executable {
            anyhow::ensure!(
                path.is_absolute() && path.is_file(),
                "node_executable must be an absolute path to a file"
            );
        }
        for (version, path) in &self.node_versions {
            ensure!(
                self.node_executable.is_some()
                    && version
                        .parse::<u16>()
                        .is_ok_and(|major| major >= 22 && major.to_string() == *version)
                    && path.is_absolute()
                    && path.is_file(),
                "node_versions requires node_executable, a major version of 22 or later and an absolute executable file path for {version:?}"
            );
        }
        for (resource, hash) in &self.node_module_sha256 {
            ensure!(
                self.node_executable.is_some()
                    && !resource.is_empty()
                    && hash.len() == 64
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "node_module_sha256 requires node_executable and a SHA-256 digest for resource {resource:?}"
            );
        }
        ensure!(
            !self.local_oxmysql || self.node_module_sha256.contains_key("oxmysql"),
            "local_oxmysql requires a pinned oxmysql Node module"
        );
        self.watchdog.validate()?;
        ensure!(
            !self.local_onesync_population || self.local_onesync,
            "local_onesync_population requires local_onesync"
        );
        ensure!(
            !self.local_onesync_extended_ids || self.local_onesync,
            "local_onesync_extended_ids requires local_onesync"
        );
        ensure!(
            !self.local_onesync || self.local_game,
            "local_onesync requires local_game"
        );
        ensure!(
            !self.local_voice || self.local_game,
            "local_voice requires local_game"
        );
        ensure!(
            !self.local_onesync || self.onesync_dictionary.is_some(),
            "local_onesync requires an onesync_dictionary path"
        );
        ensure!(
            !self.local_game
                || self
                    .tcp_endpoints
                    .iter()
                    .chain(&self.udp_endpoints)
                    .chain((!self.has_explicit_endpoints()).then_some(&self.bind))
                    .all(|address| address.ip().to_canonical().is_loopback()),
            "local_game requires a loopback bind address"
        );
        ensure!(
            !self.local_game
                || !self.has_explicit_endpoints()
                || (!self.tcp_endpoints.is_empty() && !self.udp_endpoints.is_empty()),
            "local_game requires both TCP and UDP endpoints"
        );
        ensure!(
            (1..=MAX_CLIENTS).contains(&self.max_clients()),
            "max_clients must be between 1 and {MAX_CLIENTS}"
        );
        ensure!(
            !self.local_onesync_big || self.local_onesync,
            "local_onesync_big requires local_onesync"
        );
        ensure!(
            !self.local_onesync_big || self.max_clients() <= MAX_BIG_CLIENTS,
            "local_onesync_big max_clients must be at most {MAX_BIG_CLIENTS}"
        );
        ensure!(
            !self.local_onesync_big
                || self.local_onesync_extended_ids
                || self.max_clients() < MAX_BIG_CLIENTS,
            "2048 players require local_onesync_extended_ids for four initial object IDs each"
        );
        ensure!(
            !self.local_onesync
                || self.local_onesync_big
                || self.max_clients() <= MAX_LOCAL_ONESYNC_CLIENTS,
            "local_onesync max_clients must be at most {MAX_LOCAL_ONESYNC_CLIENTS}"
        );
        ensure!(
            !self.local_game || self.local_onesync || self.max_clients() <= MAX_LEGACY_CLIENTS,
            "local_game max_clients must be at most {MAX_LEGACY_CLIENTS}"
        );
        ensure!(
            !self.resources_dir.to_string_lossy().trim().is_empty(),
            "resources_dir cannot be blank"
        );

        ensure!(
            self.system_resources_dir
                .as_ref()
                .is_none_or(|path| !path.to_string_lossy().trim().is_empty()),
            "system_resources_dir cannot be blank"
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

    pub(crate) fn has_explicit_endpoints(&self) -> bool {
        !(self.tcp_endpoints.is_empty() && self.udp_endpoints.is_empty())
    }
}

pub(crate) fn console_bool(value: &str) -> bool {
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

fn subnet_contains(range: &str, address: IpAddr) -> bool {
    let (network, prefix) = range
        .split_once('/')
        .map_or((range, None), |(network, prefix)| (network, Some(prefix)));
    let Ok(network) = network.parse::<IpAddr>() else {
        return false;
    };
    let (network, address, width) = match (network, address) {
        (IpAddr::V4(network), IpAddr::V4(address)) => {
            (u32::from(network) as u128, u32::from(address) as u128, 32)
        }
        (IpAddr::V6(network), IpAddr::V6(address)) => {
            (u128::from(network), u128::from(address), 128)
        }
        _ => return false,
    };
    let prefix = prefix.map_or(Ok(width), str::parse::<u32>);
    match prefix {
        Ok(0) => true,
        Ok(bits) if bits <= width => (network >> (width - bits)) == (address >> (width - bits)),
        _ => false,
    }
}

fn request_paranoia_setting(value: &[u8]) -> Option<i32> {
    let decimal = console_decimal_prefix(value)?;
    let value = decimal.parse::<i64>().unwrap_or_default();
    Some(value as i32)
}

pub(crate) fn console_decimal(value: &[u8]) -> Option<i32> {
    console_decimal_prefix(value)?.parse().ok()
}

fn latent_pending_count(value: &[u8]) -> Option<usize> {
    let count = console_decimal(value)?;
    (0..=254).contains(&count).then_some(count as usize)
}

fn auth_threshold(value: &[u8]) -> Option<i32> {
    console_decimal(value).filter(|level| (1..=5).contains(level))
}

pub(crate) fn console_decimal_prefix(value: &[u8]) -> Option<&str> {
    let start = value
        .iter()
        .position(|byte| !matches!(byte, b'\x09'..=b'\x0d' | b' '))?;
    let value = &value[start..];
    let sign = usize::from(matches!(value.first(), Some(b'+' | b'-')));
    let digits = value[sign..]
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    std::str::from_utf8(&value[..sign + digits]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latent_pending_limits_use_the_admission_settings() -> Result<()> {
        let config: ServerConfig = toml::from_str(
            "[convars]\nsv_netEventReassemblyMaxPendingEvents = '2'\nsv_netEventReassemblyUnlimitedPendingEvents = 'false'",
        )?;
        let state = StartupState::new(&config);
        let mut settings = StartupState::write(&state);
        assert_eq!(settings.latent_pending_limit(), 2);
        for count in [0, 1, 254] {
            settings.set_convar(LATENT_PENDING.as_bytes(), count.to_string().as_bytes());
            assert_eq!(settings.latent_pending_limit(), count);
        }
        for invalid in [b"255".as_slice(), b"-1", b"bad"] {
            assert!(
                settings
                    .set_convar(LATENT_PENDING.as_bytes(), invalid)
                    .is_none()
            );
            assert_eq!(settings.latent_pending_limit(), 254);
        }
        settings.set_convar(LATENT_UNLIMITED.as_bytes(), b"1");
        assert_eq!(settings.latent_pending_limit(), usize::MAX);
        settings.set_convar(LATENT_UNLIMITED.as_bytes(), b"false");
        assert_eq!(settings.latent_pending_limit(), 254);
        Ok(())
    }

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
    fn configures_the_local_onesync_preset_for_the_3889_executable() -> Result<()> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("server.local-onesync.toml");
        let config = ServerConfig::load(&path)?;
        assert!(config.local_onesync);
        assert!(config.local_onesync_population);
        assert!(!config.onesync_settings().unwrap().extended_ids);
        assert!(config.bind.ip().is_loopback());
        assert_eq!(config.max_clients(), MAX_LOCAL_ONESYNC_CLIENTS);
        assert_eq!(
            config.onesync_dictionary.as_deref(),
            Some(
                path.parent()
                    .unwrap()
                    .join("onesync-dictionary.bin")
                    .as_path()
            )
        );
        let convars = config.startup_convars();
        assert_eq!(convars["onesync_enabled"], "true");
        assert_eq!(convars["onesync_population"], "true");
        assert_eq!(convars["sv_defaultgamebuild"], "3889");
        assert_eq!(convars["sv_enforcegamebuild"], "3889");
        assert_eq!(convars["sv_replaceexetoswitchbuilds"], "false");
        Ok(())
    }

    #[test]
    fn preserves_explicit_local_onesync_build_settings() -> Result<()> {
        let config: ServerConfig = toml::from_str(
            "local_game = true\nlocal_onesync = true\nonesync_dictionary = 'dictionary.bin'\n[convars]\nsv_defaultGameBuild = ''\nsv_enforceGameBuild = '3258'\nsv_replaceExeToSwitchBuilds = 'true'",
        )?;
        let convars = config.startup_convars();
        assert_eq!(convars["onesync_enabled"], "true");
        assert_eq!(convars["sv_defaultgamebuild"], "");
        assert_eq!(convars["sv_enforcegamebuild"], "3258");
        assert_eq!(convars["sv_replaceexetoswitchbuilds"], "true");
        Ok(())
    }

    #[test]
    fn opts_into_extended_ids_without_changing_the_local_session_limit() -> Result<()> {
        let config: ServerConfig = toml::from_str(
            "local_game = true\nlocal_onesync = true\nlocal_onesync_extended_ids = true\nonesync_dictionary = 'dictionary.bin'\nmax_clients = 55",
        )?;
        config.validate()?;
        let settings = config.onesync_settings().unwrap();
        assert!(settings.extended_ids);
        assert!(!settings.population);
        assert_eq!(config.max_clients(), MAX_LOCAL_ONESYNC_CLIENTS);
        Ok(())
    }

    #[test]
    fn local_onesync_mode_tracks_the_enabled_transport() -> Result<()> {
        for (enabled, big, mode) in [
            (false, false, "off"),
            (true, false, "legacy"),
            (true, true, "on"),
        ] {
            let config: ServerConfig = toml::from_str(&format!(
                "local_game = true\nlocal_onesync = {enabled}\nlocal_onesync_big = {big}\nonesync_dictionary = 'dictionary.bin'"
            ))?;
            config.validate()?;
            assert_eq!(config.startup_convars()["onesync"], mode);
        }
        Ok(())
    }

    #[test]
    fn big_mode_capacity_and_id_width_are_independent() -> Result<()> {
        for (capacity, extended, allowed) in [
            (1000, false, true),
            (1000, true, true),
            (2048, false, false),
            (2048, true, true),
            (2049, true, false),
        ] {
            let config: ServerConfig = toml::from_str(&format!(
                "local_game = true\nlocal_onesync = true\nlocal_onesync_big = true\nlocal_onesync_extended_ids = {extended}\nonesync_dictionary = 'dictionary.bin'\nmax_clients = {capacity}"
            ))?;
            assert_eq!(config.validate().is_ok(), allowed);
            assert!(config.onesync_settings().unwrap().big);
            assert_eq!(config.startup_convars()["onesync_big"], "true");
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("server.toml");

        for (contents, field) in [
            (
                "[node_versions]\n'22' = 'relative'",
                "node_versions requires node_executable",
            ),
            (
                "local_oxmysql = true",
                "local_oxmysql requires a pinned oxmysql Node module",
            ),
            (
                "local_game = true\nbind = '0.0.0.0:30120'",
                "local_game requires a loopback bind address",
            ),
            (
                "local_game = true\nmax_clients = 33",
                "local_game max_clients must be at most",
            ),
            (
                "local_onesync_big = true",
                "local_onesync_big requires local_onesync",
            ),
            ("local_onesync = true", "local_onesync requires local_game"),
            (
                "local_game = true\nlocal_onesync = true\nonesync_dictionary = 'dictionary.bin'\nmax_clients = 56",
                "local_onesync max_clients must be at most",
            ),
            (
                "local_onesync_population = true",
                "local_onesync_population requires local_onesync",
            ),
            (
                "local_onesync_extended_ids = true",
                "local_onesync_extended_ids requires local_onesync",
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
