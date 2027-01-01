mod state;

use super::ServerConfig;
pub(crate) use state::{BlockList, SharedStartupState, StartupState};
use std::collections::HashMap;

pub(crate) const VOICE_ADMIN_PASSWORD: &str = "mumble_adminPass";
const SWITCHES: [(&str, bool); 4] = [
    ("mumble_allowexternalconnections", false),
    ("mumble_disableserver", false),
    ("onesync_workaround763185", false),
    ("sv_debuglatenteventacks", false),
];
const NUMBERS: [(&str, i32); 4] = [
    ("mumble_loglevel", 0),
    ("mumble_maxclientsperip", 32),
    (NET_PORT, 0),
    (PURE_VERIFY_TIMEOUT, 300),
];
pub(crate) const POOL_SIZES: &str = "sv_poolSizesIncrease";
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
const ONESYNC_REPLICATION_CONVARS: [(&str, bool); 10] = [
    ("onesync_automaticresend", false),
    ("onesync_distanceculling", true),
    ("onesync_distancecullvehicles", false),
    ("onesync_radiusfrequency", true),
    ("onesync_forcemigration", true),
    ("sv_enablefogofwar", false),
    ("sv_shotcheck", false),
    ("sv_mapnatives", false),
    ("sv_decoylearning", false),
    ("sv_randomwhtest", false),
];
const AUTH_MIN_TRUST: &str = "sv_authmintrust";
const AUTH_MAX_VARIANCE: &str = "sv_authmaxvariance";
const SERVER_VERSION: &str = "version";
const REFERENCE_VERSION: &str = if cfg!(windows) {
    "FXServer-master SERVER v1.0.0.38781 win32"
} else {
    "FXServer-master SERVER v1.0.0.38781 linux"
};
const AUTH_THRESHOLDS: [(&str, i32); 2] = [(AUTH_MIN_TRUST, 1), (AUTH_MAX_VARIANCE, 5)];
const CONSOLE_INPUT_DISABLED: &str = "con_disablenonttyreads";
const REMOVED_CONVARS: [(&str, &str); 2] = [
    (
        "sv_endpointPrivacy",
        "Player endpoint addresses are no longer exposed on any HTTP endpoint.",
    ),
    (
        "sv_exposePlayerIdentifiersInHttpEndpoint",
        "Player names and identifiers are only exposed on `/players.json` when the request is authenticated via `sv_playersToken` (using the `X-Players-Token` header or `?token=` query parameter).",
    ),
];
const VALUE_ONLY_CONVARS: [(&str, bool); 5] = [
    ("sv_endpointprivacy", false),
    ("sv_exposeplayeridentifiersinhttpendpoint", false),
    ("sv_pure_verify_client_settings", false),
    ("sv_threadedclienthttp", true),
    ("sv_useaccuratesends", true),
];
const STOCK_DEFAULTS: [(&str, &str); 21] = [
    ("mumble_allowExternalConnections", "false"),
    ("mumble_disableServer", "false"),
    ("mumble_logLevel", "0"),
    ("mumble_maxClientsPerIP", "32"),
    ("net_tcpConnLimit", "16"),
    ("onesync_logFile", ""),
    ("onesync_workaround763185", "false"),
    ("sv_debugLatentEventAcks", "false"),
    ("sv_filterRequestControl", "0"),
    ("sv_filterRequestControlSettleTimer", "30000"),
    ("sv_fogOfWarPadding", "1.2"),
    ("sv_forceIndirectListing", "false"),
    ("sv_httpHandlerConnectionTimeoutSeconds", "300"),
    ("sv_listingHostOverride", ""),
    ("sv_listingIpOverride", ""),
    ("sv_master2", ""),
    ("sv_master3", ""),
    ("sv_netHttp2", "false"),
    ("sv_protectServerEntities", "false"),
    ("sv_syncThreads", "4"),
    ("sv_tcpConnectionTimeoutSeconds", "5"),
];
const PURE_VERIFY_TIMEOUT: &str = "sv_pure_verify_client_settings_timeout_sec";
const NET_PORT: &str = "netport";
const READ_ONLY_CONVARS: [&str; 4] = [
    "sv_enforcegamebuild",
    "onesync_population",
    "sv_pure_verify_client_settings",
    PURE_VERIFY_TIMEOUT,
];
const SECRET_CONVARS: [&str; 9] = [
    VOICE_ADMIN_PASSWORD,
    "rcon_password",
    "sv_licenseKey",
    "sv_licenseKeyToken",
    "sv_playersToken",
    "sv_profileDataToken",
    "sv_prometheusBasicAuthPassword",
    "sv_prometheusBasicAuthUser",
    "sv_tebexSecret",
];
const CONVAR_NAMES: &[&str] = &[
    "con_disableNonTTYReads",
    "netPort",
    "onesync_automaticResend",
    "onesync_distanceCulling",
    "onesync_distanceCullVehicles",
    "onesync_enableInfinity",
    "onesync_forceMigration",
    "onesync_radiusFrequency",
    "resources_useSystemChat",
    "sv_allowExplosions",
    "sv_allowParticles",
    "sv_authMaxVariance",
    "sv_authMinTrust",
    "sv_blockedModels",
    "sv_blockedWeapons",
    "sv_enableFogOfWar",
    "sv_enableNetEventReassembly",
    "sv_enableNetworkedPhoneExplosions",
    "sv_enableNetworkedScriptEntityStates",
    "sv_enableNetworkedSounds",
    "sv_endpointPrivacy",
    "sv_entityLockdown",
    "sv_exposePlayerIdentifiersInHttpEndpoint",
    "sv_httpFileServerProxyOnly",
    "sv_mapNatives",
    "sv_maxClientEndpointRequestSize",
    "sv_monitorEditWarning",
    "sv_netEventReassemblyMaxPendingEvents",
    "sv_netEventReassemblyUnlimitedPendingEvents",
    "sv_performancePage",
    "sv_proxyIPRanges",
    "sv_registerMulticastDns",
    "sv_remoteRcon",
    "sv_requestParanoia",
    "sv_shotCheck",
    "sv_stateBagStrictMode",
    "sv_threadedClientHttp",
    "sv_updateNotice",
    "sv_useAccurateSends",
    "sv_websitePing",
];

const GAME_EVENT_CONVARS: [(&str, bool); 5] = [
    ("sv_allowexplosions", true),
    ("sv_allowparticles", true),
    ("sv_enablenetworkedsounds", true),
    ("sv_enablenetworkedphoneexplosions", false),
    ("sv_enablenetworkedscriptentitystates", true),
];

const SERVER_INFO_CONVARS: [(&str, &str); 13] = [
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

impl ServerConfig {
    pub(crate) fn is_redm(&self) -> bool {
        self.convars
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case("gamename"))
            .is_some_and(|(_, game)| game.eq_ignore_ascii_case("rdr3"))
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
        if self.is_redm() {
            variables.insert("gamename".into(), "rdr3".into());
            for name in ["sv_enforcegamebuild", "sv_defaultgamebuild"] {
                if variables[name] == "3889" {
                    variables.insert(name.into(), "1491".into());
                }
            }
        }
        variables.insert(POOL_SIZES.to_ascii_lowercase(), String::new());
        variables
            .entry(SERVER_VERSION.into())
            .or_insert_with(|| REFERENCE_VERSION.into());
        variables.entry("sv_icon".into()).or_default();
        variables.entry(CLIENT_ENDPOINTS.into()).or_default();
        let request_size = variables
            .entry(MAX_CLIENT_ENDPOINT_REQUEST_SIZE.into())
            .or_default();
        *request_size = console_decimal(request_size.as_bytes())
            .unwrap_or(DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE)
            .to_string();
        variables.insert("sv_hostname".into(), self.hostname.clone());
        if self.escrow.is_some() || self.online {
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
            variables.insert(
                "onesync_enableinfinity".into(),
                self.local_onesync_big.to_string(),
            );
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
        for (name, default) in [
            (LATENT_EVENTS_ENABLED, true),
            ("sv_registermulticastdns", true),
            (CONSOLE_INPUT_DISABLED, false),
        ]
        .into_iter()
        .chain(SWITCHES)
        .chain(VALUE_ONLY_CONVARS)
        .chain(GAME_EVENT_CONVARS)
        .chain(ONESYNC_REPLICATION_CONVARS)
        {
            let value = variables
                .entry(name.to_owned())
                .or_insert_with(|| default.to_string());
            *value = console_bool(value).to_string();
        }
        for (name, default) in STOCK_DEFAULTS {
            variables
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| default.into());
        }
        for (name, default) in NUMBERS {
            let value = variables
                .get(name)
                .and_then(|value| console_decimal(value.as_bytes()))
                .unwrap_or(default);
            variables.insert(name.into(), value.to_string());
        }
        variables.insert(
            "resources_usesystemchat".into(),
            self.use_system_chat().to_string(),
        );
        variables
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

fn request_paranoia_setting(value: &[u8]) -> Option<i32> {
    let decimal = console_decimal_prefix(value)?;
    let value = decimal.parse::<i64>().unwrap_or_default();
    Some(value as i32)
}

pub(crate) fn console_decimal(value: &[u8]) -> Option<i32> {
    let (value, sign) = decimal_start(value)?;
    let mut negative = 0_i32;
    for &byte in &value[sign..] {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            break;
        }
        negative = negative.checked_mul(10)?.checked_sub(i32::from(digit))?;
    }
    if value[0] == b'-' {
        Some(negative)
    } else {
        negative.checked_neg()
    }
}

fn latent_pending_count(value: &[u8]) -> Option<usize> {
    let count = console_decimal(value)?;
    (0..=254).contains(&count).then_some(count as usize)
}

fn auth_threshold(value: &[u8]) -> Option<i32> {
    console_decimal(value).filter(|level| (1..=5).contains(level))
}

fn decimal_start(value: &[u8]) -> Option<(&[u8], usize)> {
    let start = value
        .iter()
        .position(|byte| !matches!(byte, b'\x09'..=b'\x0d' | b' '))?;
    let value = &value[start..];
    let sign = usize::from(matches!(value.first(), Some(b'+' | b'-')));
    value.get(sign)?.is_ascii_digit().then_some((value, sign))
}

pub(crate) fn console_decimal_prefix(value: &[u8]) -> Option<&str> {
    let (value, sign) = decimal_start(value)?;
    let digits = value[sign..]
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .count();
    std::str::from_utf8(&value[..sign + digits]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    #[test]
    fn decimal_values_preserve_signed_limits_and_byte_prefixes() {
        for (input, expected) in [
            (b"".as_slice(), None),
            (b" \x0b\t\r\n\x0c", None),
            (b"+", None),
            (b"- 5", None),
            (b"\x0b\t+00024units", Some(24)),
            (b"\x0c-17\xff", Some(-17)),
            (b"00000000000000000000-1", Some(0)),
            (b"2147483647\0x", Some(i32::MAX)),
            (b"-2147483648suffix", Some(i32::MIN)),
            (b"2147483648", None),
            (b"-2147483649", None),
            (b"99999999999999999999999", None),
        ] {
            assert_eq!(console_decimal(input), expected);
            assert_eq!(
                console_decimal_prefix(input).and_then(|s| s.parse().ok()),
                expected
            );
        }
    }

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
}
