use std::{fs, io, path::Path};

use anyhow::{Context, Result, ensure};

use super::{Sessions, onesync::OneSync, voice::Voice};
use crate::{
    config::{ServerConfig, SharedStartupState, StartupState},
    resources::ResourceCatalog,
};

pub(super) struct ServerInstance {
    pub(super) config: ServerConfig,
    pub(super) state: SharedStartupState,
    pub(super) onesync: Option<OneSync>,
    pub(super) sessions: Option<Sessions>,
    pub(super) voice: Option<Voice>,
}

type Handler = fn(&mut ServerInstance, Option<&Path>) -> Result<()>;

#[derive(Default)]
struct OnServerCreate {
    handlers: Vec<(i32, Handler)>,
}

impl OnServerCreate {
    fn connect(&mut self, order: i32, handler: Handler) {
        self.handlers.push((order, handler));
    }

    fn dispatch(mut self, server: &mut ServerInstance, citizen: Option<&Path>) -> Result<()> {
        self.handlers.sort_by_key(|(order, _)| *order);
        for (_, handler) in self.handlers {
            handler(server, citizen)?;
        }
        Ok(())
    }
}

pub(super) fn on_server_create(
    config: ServerConfig,
    citizen: Option<&Path>,
) -> Result<(ServerInstance, ResourceCatalog)> {
    let mut server = ServerInstance {
        state: StartupState::new(&config),
        config,
        onesync: None,
        voice: None,
        sessions: None,
    };
    let mut event = OnServerCreate::default();
    event.connect(0, attach_game);
    event.connect(50, mount_resources);
    event.dispatch(&mut server, citizen)?;
    let catalog = ResourceCatalog::from_config(&server.config)?;
    Ok((server, catalog))
}

fn attach_game(server: &mut ServerInstance, _: Option<&Path>) -> Result<()> {
    let config = &server.config;
    server.onesync = config
        .onesync_settings()
        .map(|settings| {
            let path = config
                .onesync_dictionary
                .as_deref()
                .context("local_onesync requires an onesync_dictionary path")?;
            OneSync::new(path, settings, config.max_clients(), server.state.clone())
        })
        .transpose()?;
    server.voice = config.local_voice.then(Voice::default);
    server.sessions = config
        .local_game
        .then(|| Sessions::new(config.max_clients()).with_voice(server.voice.clone()));
    Ok(())
}

fn mount_resources(server: &mut ServerInstance, directory: Option<&Path>) -> Result<()> {
    let Some(directory) = directory else {
        return Ok(());
    };
    let config = &mut server.config;
    let state = &server.state;
    let configured = StartupState::read(state).text_convar("citizen_dir");
    let citizen = if configured.is_empty() {
        let path = directory
            .to_str()
            .context("non-Unicode citizen directory")?;
        StartupState::write(state).set_convar(b"citizen_dir", path.as_bytes());
        directory.to_owned()
    } else {
        config.server_root.join(configured)
    };
    if config.system_resources_dir.is_none() {
        let system = citizen.join("system_resources");
        if system.try_exists()? {
            let root = citizen
                .canonicalize()
                .context("cannot resolve citizen_dir")?;
            ensure!(
                system.canonicalize()? == root.join("system_resources"),
                "linked system_resources directory"
            );
            config.system_resources_dir = Some(system);
        }
    }
    prepare_cache(&config.server_root).context("cannot prepare server cache/files")?;
    Ok(())
}

fn prepare_cache(root: &Path) -> Result<()> {
    let mut directory = root.canonicalize()?;
    for segment in ["cache", "files"] {
        directory.push(segment);
        match fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        ensure!(
            directory.symlink_metadata()?.is_dir() && directory.canonicalize()? == directory,
            "invalid cache directory {}",
            directory.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(root: &Path, extra: &str) -> Result<ServerConfig> {
        let file = root.join("server.toml");
        fs::write(
            &file,
            format!(
                "bind = '127.0.0.1:0'\nlocal_game = true\nresources_dir = 'resources'\n{extra}"
            ),
        )?;
        ServerConfig::load(&file)
    }

    fn resource(root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        Ok(())
    }

    #[test]
    fn creation_orders_equal_priorities_and_stops_on_error() -> Result<()> {
        let data = tempfile::tempdir()?;
        let (mut server, _) = on_server_create(config(data.path(), "")?, None)?;
        assert!(server.sessions.is_some());
        assert!(!data.path().join("cache").exists());
        let mut event = OnServerCreate::default();
        event.connect(50, |_, _| anyhow::bail!("cancelled"));
        event.connect(0, |server, _| {
            server.config.start_resources.push("a".into());
            Ok(())
        });
        event.connect(0, |server, _| {
            server.config.start_resources.push("b".into());
            Ok(())
        });
        event.connect(100, |_, _| panic!("dispatch continued after cancellation"));
        assert_eq!(
            event.dispatch(&mut server, None).unwrap_err().to_string(),
            "cancelled"
        );
        assert_eq!(server.config.start_resources, ["a", "b"]);
        Ok(())
    }

    #[test]
    fn mounts_instance_resources_before_discovery_and_preserves_cache() -> Result<()> {
        let data = tempfile::tempdir()?;
        let artifact = tempfile::tempdir()?;
        let citizen = artifact.path().join("citizen");
        resource(&citizen.join("system_resources/system_fixture"))?;
        resource(&data.path().join("resources/user_fixture"))?;
        let (server, catalog) = on_server_create(config(data.path(), "")?, Some(&citizen))?;
        assert_eq!(
            catalog.discovery_names().collect::<Vec<_>>(),
            ["user_fixture", "system_fixture"]
        );
        assert!(catalog.resource("system_fixture").unwrap().system);
        assert_eq!(
            StartupState::read(&server.state).text_convar("citizen_dir"),
            citizen.to_string_lossy()
        );
        let marker = data.path().join("cache/files/keep");
        fs::write(&marker, b"existing")?;
        resource(&data.path().join("extra/explicit"))?;
        let (_, catalog) = on_server_create(
            config(data.path(), "system_resources_dir = 'extra'")?,
            Some(&citizen),
        )?;
        assert!(catalog.resource("explicit").unwrap().system);
        assert!(catalog.resource("system_fixture").is_none());
        assert_eq!(fs::read(marker)?, b"existing");
        Ok(())
    }

    #[test]
    fn rejects_cache_collisions_before_resource_startup() -> Result<()> {
        let data = tempfile::tempdir()?;
        let cache = data.path().join("cache");
        fs::write(&cache, b"keep")?;
        let result = on_server_create(config(data.path(), "")?, Some(data.path()));
        assert!(result.is_err());
        assert_eq!(fs::read(cache)?, b"keep");
        Ok(())
    }
}
