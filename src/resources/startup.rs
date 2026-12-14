use std::{
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use sha2::{Digest, Sha256};

use super::{ResourceCatalog, ResourceDefinition, ServerConfig};

pub(super) type Lookup<'a> = Option<&'a dyn Fn(&str) -> Option<Rc<ResourceDefinition>>>;

pub(crate) struct StartupCatalog {
    pub(crate) catalog: ResourceCatalog,
    resources: PathBuf,
    system: Option<PathBuf>,
    system_chat: bool,
}

impl fmt::Debug for StartupCatalog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("StartupCatalog")
    }
}

impl StartupCatalog {
    pub(crate) fn discover(config: &ServerConfig) -> Result<Self> {
        let resources = config.resources_dir.clone();
        let system = config.system_resources_dir.clone();
        let system_chat = config.use_system_chat();
        let catalog = ResourceCatalog::from_config(config)?;
        Ok(Self {
            catalog,
            resources,
            system,
            system_chat,
        })
    }
}

impl ResourceCatalog {
    pub(crate) fn for_startup(config: &mut ServerConfig) -> Result<Self> {
        if let Some(startup) = config.startup_catalog.take()
            && startup.system_chat == config.use_system_chat()
            && startup.resources == config.resources_dir
            && startup.system == config.system_resources_dir
        {
            return Self::discover_with_chat(
                &startup.resources,
                startup.system.as_deref(),
                startup.system_chat,
                Some(&|name| startup.catalog.resource(name).cloned()),
            );
        }
        Self::from_config(config)
    }
}

pub(super) fn fingerprint(path: &Path, source: &[u8]) -> Option<(PathBuf, [u8; 32])> {
    literal_manifest(source).then(|| (path.to_owned(), Sha256::digest(source).into()))
}

fn literal_manifest(source: &[u8]) -> bool {
    let Ok(source) = std::str::from_utf8(source) else {
        return false;
    };
    source.lines().all(|line| {
        let line = line.trim_ascii();
        if line.is_empty() {
            return true;
        }
        let Some((key, literal)) = line.split_once([' ', '\t']) else {
            return false;
        };
        if !matches!(
            key,
            "fx_version"
                | "game"
                | "server_only"
                | "server_script"
                | "shared_script"
                | "client_script"
                | "file"
                | "author"
                | "description"
                | "version"
                | "dependency"
                | "provide"
                | "lua54"
                | "ui_page"
                | "resource_manifest_version"
        ) {
            return false;
        }
        let literal = literal.trim_ascii_start();
        let Some(quote @ ('\'' | '"')) = literal.chars().next() else {
            return false;
        };
        literal[1..]
            .strip_suffix(quote)
            .is_some_and(|value| !value.contains([quote, '\\', '\r']))
    })
}

#[test]
fn only_plain_metadata_calls_can_skip_reevaluation() {
    assert!(literal_manifest(
        b"fx_version 'cerulean'\r\ngame \"gta5\"\nserver_script 'unit*.lua'"
    ));
    for source in [
        "version('x' .. math.random())",
        "description 'one'; print 'two'",
        "print 'hello'",
        "game 'gta5'\rversion(math.random())",
        "description 'escaped\\'value'",
        "server_scripts {'a.lua', 'b.lua'}",
    ] {
        assert!(!literal_manifest(source.as_bytes()), "{source}");
    }
}
