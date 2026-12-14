use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use sha2::{Digest, Sha256};

use super::{ResourceCatalog, ResourceDefinition, ServerConfig};

type Fingerprints = HashMap<String, (PathBuf, [u8; 32])>;

pub(crate) struct StartupCatalog {
    pub(crate) catalog: ResourceCatalog,
    resources: PathBuf,
    system: Option<PathBuf>,
    system_chat: bool,
    fingerprints: Fingerprints,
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
        let mut fingerprints = Fingerprints::new();
        let catalog = ResourceCatalog::discover_with_chat(
            &resources,
            system.as_deref(),
            system_chat,
            Discovery::Capture(&mut fingerprints),
        )?;
        Ok(Self {
            catalog,
            resources,
            system,
            system_chat,
            fingerprints,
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
                Discovery::Reuse(&startup),
            );
        }
        Self::from_config(config)
    }
}

pub(super) enum Discovery<'a> {
    Fresh,
    Capture(&'a mut Fingerprints),
    Reuse(&'a StartupCatalog),
}

impl Discovery<'_> {
    pub(super) fn cached(
        &mut self,
        name: &str,
        manifest: &Path,
        source: &[u8],
    ) -> Option<Rc<ResourceDefinition>> {
        match self {
            Self::Fresh => None,
            Self::Capture(fingerprints) => {
                if literal_manifest(source) {
                    fingerprints.insert(
                        name.to_owned(),
                        (manifest.to_owned(), Sha256::digest(source).into()),
                    );
                } else {
                    fingerprints.remove(name);
                }
                None
            }
            Self::Reuse(startup) => {
                let (path, digest) = startup.fingerprints.get(name)?;
                if path != manifest || Sha256::digest(source).as_slice() != digest {
                    return None;
                }
                startup.catalog.resource(name).cloned()
            }
        }
    }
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
