use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use super::*;
use crate::config::{FileServers, MAX_CLIENTS, PlayersToken, private_convar};

pub(crate) type SharedStartupState = Arc<RwLock<StartupState>>;

#[derive(Clone, Copy)]
pub(crate) enum BlockList {
    Models,
    Weapons,
}

impl BlockList {
    fn convar(self) -> &'static [u8] {
        match self {
            Self::Models => b"sv_blockedmodels",
            Self::Weapons => b"sv_blockedweapons",
        }
    }
}

fn numeric_hash(text: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(text).ok()?;
    if let Some(digits) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(digits, 16).ok();
    }
    let number = text.parse::<i64>().ok()?;
    u32::try_from(number)
        .ok()
        .or_else(|| i32::try_from(number).ok().map(|number| number as u32))
}

pub(crate) struct StartupState {
    pub(crate) escrow: Option<crate::escrow::Service>,
    convars: HashMap<Vec<u8>, Vec<u8>>,
    convar_names: HashMap<Vec<u8>, Vec<u8>>,
    server_info: HashMap<Vec<u8>, Vec<u8>>,
    status_revision: u64,
    pub(crate) primary_tcp_port: Option<u16>,
    configured: bool,
    pub(crate) server_icon: Option<String>,
    pub(crate) convar_changes: tokio::sync::broadcast::Sender<Vec<u8>>,
    pub(crate) listing_refresh: tokio::sync::watch::Sender<()>,
    replicated: HashSet<Vec<u8>>,
    replication_revision: u64,
    database_url: Option<String>,
    convar_readers: HashMap<Vec<u8>, HashSet<String>>,
    players_token: PlayersToken,
    pub(crate) rcon_password: PlayersToken,
    pub(crate) voice_admin_password: PlayersToken,
    pub(crate) perf_credentials: crate::metrics::Credentials,
    pub(crate) metrics: crate::metrics::Metrics,
    pub(crate) performance: Arc<crate::performance::Page>,
    profile_token: PlayersToken,
    pub(crate) listing_private: bool,
    temporary_bans: HashMap<String, (std::time::Instant, String)>,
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
            .filter(|(name, _)| !private_convar(name))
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
        for name in CONVAR_NAMES
            .iter()
            .copied()
            .chain(STOCK_DEFAULTS.map(|(name, _)| name))
        {
            convar_names.insert(
                name.as_bytes().to_ascii_lowercase(),
                name.as_bytes().to_vec(),
            );
        }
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
            primary_tcp_port: None,
            configured: false,
            server_icon: None,
            convar_changes: tokio::sync::broadcast::channel(1024).0,
            listing_refresh: tokio::sync::watch::channel(()).0,
            replicated: HashSet::new(),
            replication_revision: 0,
            database_url: std::env::var("FXSERVER_OXMYSQL_URL").ok(),
            convar_readers: HashMap::new(),
            players_token: config.players_token,
            rcon_password: config.rcon_password,
            voice_admin_password: config.voice_admin_password,
            perf_credentials: crate::metrics::Credentials::from_convars(&config.convars),
            metrics: crate::metrics::Metrics::default(),
            performance: Arc::default(),
            profile_token: config.profile_token,
            listing_private: false,
            temporary_bans: HashMap::new(),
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

    pub(crate) fn blocks(&self, list: BlockList, hash: u32) -> bool {
        let Some(names) = self.convar(list.convar()).filter(|names| !names.is_empty()) else {
            return false;
        };
        names
            .split(|byte| matches!(byte, b',' | b';') || byte.is_ascii_whitespace())
            .filter(|name| !name.is_empty())
            .any(|name| {
                crate::hash::rage_hash(name.to_ascii_lowercase()) == hash
                    || numeric_hash(name) == Some(hash)
            })
    }

    pub(crate) fn latent_pending_limit(&self) -> usize {
        if self.convar(LATENT_UNLIMITED.as_bytes()) == Some(b"true") {
            return usize::MAX;
        }
        self.convar(LATENT_PENDING.as_bytes())
            .and_then(latent_pending_count)
            .unwrap_or(DEFAULT_LATENT_PENDING)
    }

    pub(crate) fn logs_latent_acknowledgements(&self) -> bool {
        self.convar(b"sv_debuglatenteventacks") == Some(b"true")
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

    pub(crate) fn game_name(&self) -> &'static str {
        if self.convar(b"gamename") == Some(b"rdr3") {
            "rdr3"
        } else {
            "gta5"
        }
    }

    pub(crate) fn set_convar(&mut self, name: &[u8], value: &[u8]) -> Option<Vec<u8>> {
        let normalized = name.to_ascii_lowercase();
        let value = match normalized.as_slice() {
            b"gamename" => return None,
            b"sv_lan" if self.escrow.is_some() => b"false".to_vec(),
            b"sv_scripthookallowed"
            | b"sv_enhancedhostsupport"
            | b"sv_enforcesteamauth"
            | b"sv_lan"
            | b"sv_registermulticastdns"
            | b"sv_statebagstrictmode"
            | b"sv_httpfileserverproxyonly"
            | b"resources_usesystemchat"
            | b"sv_neteventreassemblyunlimitedpendingevents"
            | b"sv_enableneteventreassembly"
            | b"sv_allowexplosions"
            | b"sv_allowparticles"
            | b"sv_enablenetworkedsounds"
            | b"sv_enablenetworkedphoneexplosions"
            | b"sv_enablenetworkedscriptentitystates"
            | b"sv_enablefogofwar"
            | b"sv_shotcheck"
            | b"sv_mapnatives"
            | b"sv_decoylearning"
            | b"sv_randomwhtest"
            | b"onesync_distanceculling"
            | b"onesync_distancecullvehicles"
            | b"onesync_radiusfrequency"
            | b"onesync_automaticresend"
            | b"onesync_forcemigration"
            | b"con_disablenonttyreads"
            | b"mumble_allowexternalconnections"
            | b"mumble_disableserver"
            | b"onesync_workaround763185"
            | b"sv_debuglatenteventacks"
            | b"sv_endpointprivacy"
            | b"sv_exposeplayeridentifiersinhttpendpoint"
            | b"sv_pure_verify_client_settings"
            | b"sv_threadedclienthttp"
            | b"sv_useaccuratesends" => {
                let boolean = console_bool(&String::from_utf8_lossy(value));
                boolean.to_string().into_bytes()
            }
            b"sv_purelevel"
            | b"sv_maxclientendpointrequestsize"
            | b"netport"
            | b"mumble_loglevel"
            | b"mumble_maxclientsperip"
            | b"sv_pure_verify_client_settings_timeout_sec" => {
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
        if self.convar_changes.receiver_count() > 0 {
            let _ = self.convar_changes.send(name.clone());
        }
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

    pub(crate) fn temporary_ban(
        &mut self,
        identifiers: &[String],
        reason: String,
        now: std::time::Instant,
    ) {
        let Some(license) = identifiers
            .iter()
            .find(|id| id.starts_with("license:") && id.len() > 8)
        else {
            return;
        };
        self.temporary_bans.retain(|_, (until, _)| *until > now);
        self.temporary_bans.insert(
            license.clone(),
            (now + std::time::Duration::from_secs(3600), reason),
        );
    }

    pub(crate) fn temporary_ban_reason(
        &self,
        identifiers: &[String],
        now: std::time::Instant,
    ) -> Option<&str> {
        identifiers.iter().find_map(|identifier| {
            let (until, reason) = self.temporary_bans.get(identifier)?;
            (*until > now).then_some(reason.as_str())
        })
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

    pub(crate) fn finish_configuration(&mut self) {
        self.configured = true;
        for (name, reason) in REMOVED_CONVARS {
            if self.convar(name.as_bytes()) == Some(b"true") {
                crate::console::error!(
                    "Warning: `{name}` has been removed. {reason} Please remove this ConVar from your server configuration."
                );
            }
        }
    }

    pub(crate) fn read_only(&self, name: &[u8]) -> bool {
        self.configured
            && READ_ONLY_CONVARS
                .iter()
                .any(|entry| name.eq_ignore_ascii_case(entry.as_bytes()))
    }

    pub(crate) fn reads_redirected_console(&self) -> bool {
        self.convar(CONSOLE_INPUT_DISABLED.as_bytes()) != Some(b"true")
    }

    pub(crate) fn display_name(&self, name: &str) -> String {
        let known = self.convar_names.get(name.to_ascii_lowercase().as_bytes());
        known.map_or_else(
            || name.to_owned(),
            |name| String::from_utf8_lossy(name).into_owned(),
        )
    }

    pub(crate) fn named_convars(&self) -> impl Iterator<Item = (String, String)> {
        self.convars
            .iter()
            .filter(|(key, _)| !std::str::from_utf8(key).is_ok_and(private_convar))
            .map(|(key, value)| {
                let name = self.convar_names.get(key).unwrap_or(key);
                (
                    String::from_utf8_lossy(name).into_owned(),
                    String::from_utf8_lossy(value).into_owned(),
                )
            })
            .chain(SECRET_CONVARS.map(|name| (name.to_owned(), String::new())))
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
        if name.eq_ignore_ascii_case(SERVER_VERSION.as_bytes()) {
            eprintln!("Warning: '{SERVER_VERSION}' is an internal ConVar and cannot be changed.");
            return None;
        }
        if self.read_only(name) {
            crate::console::error!(
                "Warning: '{}' is read only. Try using `+set` in the command line.",
                String::from_utf8_lossy(name)
            );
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
        if !self.can_read_convar(Some(resource), name) {
            return None;
        }
        if name.eq_ignore_ascii_case(b"mysql_connection_string")
            && let Some(url) = &self.database_url
        {
            return Some(url.as_bytes());
        }
        self.convar(name)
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

    pub(crate) fn join_code(&self) -> Option<String> {
        let base = self.text_convar("web_baseUrl");
        let (_, code) = base.split_once(".users.cfx.re")?.0.rsplit_once('-')?;
        (!code.is_empty() && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .then(|| code.to_owned())
    }

    pub(crate) fn text_convar(&self, name: &str) -> String {
        self.convar(name.as_bytes())
            .map(String::from_utf8_lossy)
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_default()
    }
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
