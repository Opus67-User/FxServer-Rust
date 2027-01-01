use super::{PlayersToken, ServerConfig, VOICE_ADMIN_PASSWORD, startup};
use anyhow::{Context, Result};
use std::{ffi::OsString, fs, path::Path};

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
                config.portable_profile(package, !from_toml, tx_child)?;
            }
            startup::configure_with_license(&mut config, args, &root, license)?;
            return Ok(config);
        }

        let mut config = Self::load(Path::new(first))?;
        if let Some(package) = package {
            config.portable_profile(package, false, false)?;
            config.validate()?;
        }
        if !rest.is_empty() {
            let root = std::env::current_dir().context("cannot read the working directory")?;
            startup::configure_with_license(&mut config, rest, &root, license)?;
        }
        Ok(config)
    }

    pub(super) fn portable_profile(
        &mut self,
        package: &Path,
        external: bool,
        dashboard: bool,
    ) -> Result<()> {
        self.node_executable
            .get_or_insert_with(|| package.join(if cfg!(windows) { "node.exe" } else { "node" }));
        self.portable = true;
        let dashboard_root = package
            .join(crate::portable::RUNTIME)
            .join("rust-resources");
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
        if external {
            self.local_game = true;
            self.local_onesync = true;
            self.local_onesync_big = true;
            self.local_onesync_extended_ids = true;
            self.local_onesync_population = true;
            self.local_voice = true;
            self.onesync_dictionary = Some(package.join("onesync-dictionary.bin"));
            self.max_clients = Some(32);
            for name in ["sv_statebagstrictmode", "sv_protectserverentities"] {
                self.convars
                    .entry(name.into())
                    .or_insert_with(|| "true".into());
            }
        }
        self.online = self.local_game
            && crate::network::NetworkMode::load(package)?
                .is_some_and(|mode| mode != crate::network::NetworkMode::Local);
        if self.online {
            self.bind.set_ip(std::net::Ipv4Addr::UNSPECIFIED.into());
            self.convars
                .entry("sv_master1".into())
                .or_insert_with(|| crate::server::PUBLIC_LIST.into());
        }
        Ok(())
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration {}", path.display()))?;
        let mut config: Self = toml::from_str(&contents)
            .with_context(|| format!("cannot parse configuration {}", path.display()))?;
        config.convars.retain(|name, value| {
            if name.eq_ignore_ascii_case("sv_tebexSecret") {
                config.tebex.0 = std::mem::take(value).into();
                false
            } else if name.eq_ignore_ascii_case("sv_playersToken") {
                config.players_token = PlayersToken::new(value);
                false
            } else if name.eq_ignore_ascii_case("rcon_password") {
                config.rcon_password = PlayersToken::new(value);
                false
            } else if name.eq_ignore_ascii_case(VOICE_ADMIN_PASSWORD) {
                config.voice_admin_password = PlayersToken::new(value);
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
}
