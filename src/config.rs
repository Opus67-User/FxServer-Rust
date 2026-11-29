use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ServerConfig {
    pub(crate) bind: SocketAddr,
    pub(crate) hostname: String,
    pub(crate) gametype: String,
    pub(crate) mapname: String,
    pub(crate) max_clients: u16,
    pub(crate) resources_dir: PathBuf,
    pub(crate) start_resources: Vec<String>,
    convars: BTreeMap<String, String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 30120)),
            hostname: String::from("FxServer-Rust"),
            gametype: String::from("Freeroam"),
            mapname: String::from("San Andreas"),
            max_clients: 32,
            resources_dir: PathBuf::from("resources"),
            start_resources: Vec::new(),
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
        let mut variables: HashMap<_, _> = self
            .convars
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
            .collect();
        variables.extend(
            [
                ("sv_hostname", self.hostname.clone()),
                ("gametype", self.gametype.clone()),
                ("mapname", self.mapname.clone()),
                ("sv_maxclients", self.max_clients.to_string()),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        );
        variables
    }

    fn validate(&self) -> Result<()> {
        for (field, value) in [
            ("hostname", self.hostname.as_str()),
            ("gametype", self.gametype.as_str()),
            ("mapname", self.mapname.as_str()),
        ] {
            ensure!(!value.trim().is_empty(), "{field} cannot be blank");
        }

        ensure!(
            self.max_clients > 0,
            "max_clients must be greater than zero"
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
        assert_eq!(config.hostname, "FxServer-Rust");
        assert_eq!(config.max_clients, 32);
        Ok(())
    }

    #[test]
    fn rejects_invalid_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("server.toml");

        for (contents, field) in [
            ("max_clients = 0", "max_clients"),
            ("hostname = '  '", "hostname"),
            ("gametype = ''", "gametype"),
            ("mapname = ''", "mapname"),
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
