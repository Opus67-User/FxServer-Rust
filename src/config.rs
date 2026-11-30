use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

const MAX_CLIENTS: u16 = 2049;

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

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ServerConfig {
    pub(crate) bind: SocketAddr,
    pub(crate) resources_dir: PathBuf,
    pub(crate) start_resources: Vec<String>,
    pub(crate) resource_write_permissions: BTreeMap<String, Vec<String>>,
    hostname: String,
    gametype: Option<String>,
    mapname: Option<String>,
    max_clients: u16,
    convars: BTreeMap<String, String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 30120)),
            hostname: String::from("default FXServer"),
            gametype: None,
            mapname: None,
            max_clients: 30,
            resources_dir: PathBuf::from("resources"),
            start_resources: Vec::new(),
            resource_write_permissions: BTreeMap::new(),
            convars: BTreeMap::new(),
        }
    }
}

impl ServerConfig {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration {}", path.display()))?;
        let mut config: Self = toml::from_str(&contents)
            .with_context(|| format!("cannot parse configuration {}", path.display()))?;
        config
            .validate()
            .with_context(|| format!("invalid configuration {}", path.display()))?;

        if config.resources_dir.is_relative() {
            let directory = path.parent().unwrap_or_else(|| Path::new("."));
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
        variables.insert("sv_maxclients".into(), self.max_clients.to_string());
        for (name, value) in [("gametype", &self.gametype), ("mapname", &self.mapname)] {
            if let Some(value) = value {
                variables.insert(name.into(), value.clone());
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

    pub(crate) fn use_system_chat(&self) -> bool {
        self.convars
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("resources_useSystemChat"))
            .is_none_or(|(_, value)| console_bool(value))
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=MAX_CLIENTS).contains(&self.max_clients),
            "max_clients must be between 1 and {MAX_CLIENTS}"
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
        assert_eq!(config.max_clients, 30);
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
