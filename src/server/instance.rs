use std::{fs, io, path::Path};

use anyhow::{Context, Result, bail, ensure};

use super::{Sessions, onesync::OneSync, voice::Voice};
use crate::{
    config::{ServerConfig, SharedStartupState, StartupCommand, StartupState},
    resources::ResourceCatalog,
};

pub(super) struct ServerInstance {
    pub(super) config: ServerConfig,
    pub(super) state: SharedStartupState,
    pub(super) onesync: Option<OneSync>,
    pub(super) sessions: Option<Sessions>,
    pub(super) voice: Option<Voice>,
}

const MAP_SETTINGS: [&str; 3] = ["sv_enableFogOfWar", "sv_shotCheck", "sv_lineOfSight"];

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
    let catalog = ResourceCatalog::for_startup(&mut server.config)?;
    Ok((server, catalog))
}

fn attach_game(server: &mut ServerInstance, _: Option<&Path>) -> Result<()> {
    let config = &mut server.config;
    let enabled = |name: &str| StartupState::read(&server.state).text_convar(name) == "true";
    let requested: Vec<_> = MAP_SETTINGS
        .into_iter()
        .filter(|name| enabled(name))
        .collect();
    if !config.local_onesync
        && let Some(name) = requested.first()
    {
        bail!("{name} requires OneSync");
    }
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
    for name in requested {
        if !enabled(name) {
            skip_assignments(&mut config.startup_commands, name);
        }
    }
    let voice_disabled = crate::config::console_bool(
        &StartupState::read(&server.state).text_convar("mumble_disableServer"),
    );
    server.voice =
        (config.local_voice && !voice_disabled).then(|| Voice::new(server.state.clone()));
    let commerce = super::commerce::Service::configured(&config.tebex)?;
    server.sessions = config.local_game.then(|| {
        Sessions::new(config.max_clients())
            .with_commerce(commerce)
            .with_online(config.online)
            .with_voice(server.voice.clone())
            .with_proxies(server.state.clone())
    });
    Ok(())
}

fn skip_assignments(commands: &mut Vec<StartupCommand>, setting: &str) {
    commands.retain_mut(|command| match command {
        StartupCommand::Set { name, .. } => !name.eq_ignore_ascii_case(setting),
        StartupCommand::Assign(input) => !input.name.eq_ignore_ascii_case(setting),
        StartupCommand::Exec(file) => {
            skip_assignments(file, setting);
            true
        }
        _ => true,
    });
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
    use std::rc::Rc;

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

    #[test]
    fn fog_fallback_survives_startup_replay_and_preserves_other_commands() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut config = exec_config(
            root.path(),
            "set sv_enableFogOfWar true\nsv_enableFogOfWar 1\nset keep_setting ok",
        )?;
        let state = StartupState::new(&config);
        assert_eq!(
            StartupState::read(&state).text_convar("sv_enableFogOfWar"),
            "true"
        );
        StartupState::write(&state).set_convar(b"sv_enableFogOfWar", b"false");
        skip_assignments(&mut config.startup_commands, "sv_enableFogOfWar");
        for action in StartupCommand::flatten(&config.startup_commands) {
            action.apply(&state);
        }
        let state = StartupState::read(&state);
        assert_eq!(state.text_convar("sv_enableFogOfWar"), "false");
        assert_eq!(state.text_convar("keep_setting"), "ok");
        Ok(())
    }

    fn resource(root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        Ok(())
    }

    fn exec_config(root: &Path, contents: &str) -> Result<ServerConfig> {
        let probe = root.join("resources/[local]/probe");
        resource(&probe)?;
        fs::write(probe.join("start.cfg"), contents)?;
        let file = root.join("server.toml");
        fs::write(&file, "resources_dir = 'resources'")?;
        ServerConfig::load_args(
            &[file.into(), "+exec".into(), "@probe/start.cfg".into()],
            None,
        )
    }

    #[test]
    fn nested_resource_configs_reuse_the_catalog_once_and_enforce_boundaries() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let child = root.join("resources/child");
        resource(&child)?;
        fs::write(
            child.join("nested.cfg"),
            "ensure child\nexec @child/../outside.cfg\nexec @child/.fxap",
        )?;
        fs::write(child.join(".fxap"), "ensure forbidden")?;
        fs::write(root.join("resources/outside.cfg"), "ensure forbidden")?;
        let config = exec_config(root, "exec @child/nested.cfg")?;
        let startup = &config.startup_catalog.as_ref().unwrap().catalog;
        let original = startup.resource("child").unwrap().clone();
        let order: Vec<_> = startup.registry_names().map(str::to_owned).collect();
        let (server, catalog) = on_server_create(config, None)?;
        assert!(Rc::ptr_eq(&original, catalog.resource("child").unwrap()));
        assert!(server.config.startup_catalog.is_none());
        assert!(catalog.registry_names().eq(order));
        assert!(
            matches!(StartupCommand::flatten(&server.config.startup_commands).as_slice(), [
            StartupCommand::Console(command),
            StartupCommand::Notice { message: parent, .. },
            StartupCommand::Notice { message: protected, .. }
        ] if command.name == "ensure" && command.args == ["child"]
            && parent.ends_with("@child/../outside.cfg") && protected.ends_with("@child/.fxap"))
        );
        Ok(())
    }

    #[test]
    fn startup_observes_changed_roots_chat_and_mounts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        resource(&root.join("resources/chat"))?;
        resource(&root.join("citizen/system_resources/chat"))?;
        let config = exec_config(root, "set resources_useSystemChat false")?;
        assert!(
            config
                .startup_catalog
                .as_ref()
                .unwrap()
                .catalog
                .resource("chat")
                .unwrap()
                .system
        );
        assert!(
            !on_server_create(config, None)?
                .1
                .resource("chat")
                .unwrap()
                .system
        );

        let mut config = exec_config(root, "")?;
        config.resources_dir = root.join("other");
        resource(&config.resources_dir.join("replacement"))?;
        let (_, catalog) = on_server_create(config, None)?;
        assert!(catalog.resource("probe").is_none());
        assert!(catalog.resource("replacement").is_some());

        let citizen = root.join("artifact/citizen");
        resource(&citizen.join("system_resources/mounted"))?;
        let (_, catalog) = on_server_create(exec_config(root, "")?, Some(&citizen))?;
        assert!(catalog.resource("mounted").unwrap().system);
        assert!(catalog.resource("chat").is_none());
        Ok(())
    }

    #[test]
    fn startup_checks_contents_even_with_unchanged_size_and_timestamp() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let config = exec_config(root, "")?;
        let path = root.join("resources/[local]/probe/fxmanifest.lua");
        let modified = path.metadata()?.modified()?;
        fs::write(&path, "fx_version 'cerulean'\ngame 'rdr3'")?;
        fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(modified)?;
        let (_, catalog) = on_server_create(config, None)?;
        assert_eq!(
            catalog.resource("probe").unwrap().metadata.entries(b"game"),
            [b"rdr3".to_vec()]
        );
        Ok(())
    }

    #[test]
    fn startup_distinguishes_identical_legacy_and_modern_sources() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = exec_config(temp.path(), "")?;
        let path = temp.path().join("resources/[local]/probe");
        fs::rename(path.join("fxmanifest.lua"), path.join("__resource.lua"))?;
        let (_, catalog) = on_server_create(config, None)?;
        let probe = catalog.resource("probe").unwrap();
        assert!(probe.metadata.entries(b"is_cfxv2").is_empty());
        Ok(())
    }

    #[test]
    fn startup_rechecks_missing_manifests_new_categories_and_duplicates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let resources = root.join("resources");
        fs::create_dir_all(resources.join("empty"))?;
        let config = exec_config(root, "")?;
        resource(&resources.join("empty"))?;
        assert!(
            on_server_create(config, None)?
                .1
                .resource("empty")
                .is_some()
        );

        let config = exec_config(root, "")?;
        resource(&resources.join("[new]/added"))?;
        assert!(
            on_server_create(config, None)?
                .1
                .resource("added")
                .is_some()
        );

        let winner = resources.join("probe");
        resource(&winner)?;
        fs::write(winner.join("start.cfg"), "ensure winner")?;
        let config = exec_config(root, "ensure ignored")?;
        let (server, catalog) = on_server_create(config, None)?;
        assert_eq!(
            catalog.resource("probe").unwrap().root,
            winner.canonicalize()?
        );
        assert!(
            matches!(StartupCommand::flatten(&server.config.startup_commands).as_slice(), [StartupCommand::Console(command)] if command.args == ["winner"])
        );
        Ok(())
    }

    #[test]
    fn startup_reevaluates_dynamic_manifests_alongside_reused_literals() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let path = root.join("resources/dynamic");
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("fxmanifest.lua"),
            "version('one' .. math.random())",
        )?;
        let config = exec_config(root, "")?;
        let startup = &config.startup_catalog.as_ref().unwrap().catalog;
        let original = startup.resource("dynamic").unwrap().clone();
        let literal = startup.resource("probe").unwrap().clone();
        let (_, catalog) = on_server_create(config, None)?;
        assert!(!Rc::ptr_eq(&original, catalog.resource("dynamic").unwrap()));
        assert!(Rc::ptr_eq(&literal, catalog.resource("probe").unwrap()));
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
