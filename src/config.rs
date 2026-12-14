mod convars;
mod file_servers;
mod load;
mod startup;
mod validation;

pub(crate) use convars::{
    ConvarMode, DEFAULT_LATENT_PENDING, DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE, EntityLockdown,
    POOL_SIZES, SharedStartupState, StartupState, console_bool, console_decimal,
    console_decimal_prefix,
};
pub(crate) use file_servers::FileServers;
pub(crate) use startup::{ConsoleInput, ResourceCommand, StartupCommand, private_convar};

use std::{
    collections::{BTreeMap, HashSet},
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const MAX_CLIENTS: u16 = 2049;
const MAX_LEGACY_CLIENTS: u16 = 32;
pub(crate) const MAX_LOCAL_ONESYNC_CLIENTS: u16 = 55;
pub(crate) const MAX_BIG_CLIENTS: u16 = 2048;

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
    #[serde(skip)]
    pub(crate) startup_catalog: Option<Box<crate::resources::StartupCatalog>>,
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
    pub(crate) online: bool,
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
            startup_catalog: None,
            managed: None,
            trusted_builds: BTreeMap::new(),
            watchdog: Default::default(),
            server_root: PathBuf::from("."),
            json_decode_bytes: BTreeMap::new(),
            database_url: DatabaseUrl::default(),
            portable: false,
            online: false,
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

    pub(crate) fn has_explicit_endpoints(&self) -> bool {
        !(self.tcp_endpoints.is_empty() && self.udp_endpoints.is_empty())
    }
}

#[cfg(test)]
mod tests;
