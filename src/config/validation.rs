use super::{
    MAX_BIG_CLIENTS, MAX_CLIENTS, MAX_LEGACY_CLIENTS, MAX_LOCAL_ONESYNC_CLIENTS, ManagedConfig,
    ServerConfig, WatchdogSettings,
};
use anyhow::{Result, ensure};
use std::collections::HashSet;

impl ManagedConfig {
    fn validate(&self) -> Result<()> {
        ensure!(cfg!(windows), "the classic managed host requires Windows");
        ensure!(
            self.host.is_absolute() && self.host.is_file(),
            "managed.host must be an absolute path to a file"
        );
        for (resource, hash) in &self.assemblies {
            ensure!(
                hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid managed SHA-256 for {resource}"
            );
        }
        for (resource, dependencies) in &self.dependencies {
            ensure!(
                self.assemblies.contains_key(resource) && dependencies.len() <= 32,
                "invalid managed dependency set for {resource}"
            );
            let mut names = HashSet::new();
            for (file, hash) in dependencies {
                let filename = file.rsplit('/').next().unwrap_or_default();
                let stem = filename.strip_suffix(".dll").unwrap_or_default();
                ensure!(
                    !stem.is_empty()
                        && !stem.ends_with('.')
                        && file.split('/').all(|segment| !segment.is_empty()
                            && !segment.starts_with('.')
                            && !segment.ends_with('.')
                            && segment
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)))
                        && names.insert(filename.to_ascii_lowercase())
                        && !stem.eq_ignore_ascii_case("CitizenFX.Core.Server")
                        && !stem.eq_ignore_ascii_case("Host")
                        && hash.len() == 64
                        && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                    "invalid managed dependency {file} for {resource}"
                );
            }
        }
        Ok(())
    }
}

impl WatchdogSettings {
    fn validate(self) -> Result<()> {
        ensure!(
            self.warn_after_ms > 0,
            "watchdog.warn_after_ms must be positive"
        );
        ensure!(
            self.shutdown_after_ms == 0 || self.shutdown_after_ms > self.warn_after_ms,
            "watchdog.shutdown_after_ms must exceed warn_after_ms or be zero"
        );
        Ok(())
    }
}

impl ServerConfig {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(managed) = &self.managed {
            managed.validate()?;
        }
        self.validate_scripts()?;
        self.watchdog.validate()?;
        self.validate_game()?;
        self.validate_resources()
    }

    fn validate_scripts(&self) -> Result<()> {
        for (resource, bytes) in &self.json_decode_bytes {
            ensure!(
                (1..=2_097_152).contains(bytes),
                "json_decode_bytes must be between 1 and 2097152 for {resource:?}"
            );
        }
        if let Some(path) = &self.node_executable {
            anyhow::ensure!(
                path.is_absolute() && path.is_file(),
                "node_executable must be an absolute path to a file"
            );
        }
        for (version, path) in &self.node_versions {
            ensure!(
                self.node_executable.is_some()
                    && version
                        .parse::<u16>()
                        .is_ok_and(|major| major >= 22 && major.to_string() == *version)
                    && path.is_absolute()
                    && path.is_file(),
                "node_versions requires node_executable, a major version of 22 or later and an absolute executable file path for {version:?}"
            );
        }
        for (resource, hash) in &self.node_module_sha256 {
            ensure!(
                self.node_executable.is_some()
                    && !resource.is_empty()
                    && hash.len() == 64
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "node_module_sha256 requires node_executable and a SHA-256 digest for resource {resource:?}"
            );
        }
        ensure!(
            self.node_native_resources.is_empty()
                || (self.node_executable.is_some()
                    && self
                        .node_native_resources
                        .iter()
                        .all(|name| !name.is_empty())),
            "node_native_resources requires node_executable and resource names"
        );
        ensure!(
            !self.local_oxmysql || self.node_executable.is_some(),
            "local_oxmysql requires node_executable"
        );
        Ok(())
    }

    fn validate_game(&self) -> Result<()> {
        ensure!(
            !self.is_redm() || !self.local_onesync,
            "RedM replication is unavailable, disable local_onesync"
        );
        ensure!(
            !self.local_onesync_population || self.local_onesync,
            "local_onesync_population requires local_onesync"
        );
        ensure!(
            !self.local_onesync_extended_ids || self.local_onesync,
            "local_onesync_extended_ids requires local_onesync"
        );
        ensure!(
            !self.local_onesync || self.local_game,
            "local_onesync requires local_game"
        );
        ensure!(
            !self.local_voice || self.local_game,
            "local_voice requires local_game"
        );
        ensure!(
            !self.local_onesync || self.onesync_dictionary.is_some(),
            "local_onesync requires an onesync_dictionary path"
        );
        ensure!(
            !self.local_game
                || self.online
                || self
                    .tcp_endpoints
                    .iter()
                    .chain(&self.udp_endpoints)
                    .chain((!self.has_explicit_endpoints()).then_some(&self.bind))
                    .all(|address| address.ip().to_canonical().is_loopback()),
            "local_game requires a loopback bind address"
        );
        ensure!(
            !self.local_game
                || !self.has_explicit_endpoints()
                || (!self.tcp_endpoints.is_empty() && !self.udp_endpoints.is_empty()),
            "local_game requires both TCP and UDP endpoints"
        );
        ensure!(
            (1..=MAX_CLIENTS).contains(&self.max_clients()),
            "max_clients must be between 1 and {MAX_CLIENTS}"
        );
        ensure!(
            !self.local_onesync_big || self.local_onesync,
            "local_onesync_big requires local_onesync"
        );
        ensure!(
            !self.local_onesync_big || self.max_clients() <= MAX_BIG_CLIENTS,
            "local_onesync_big max_clients must be at most {MAX_BIG_CLIENTS}"
        );
        ensure!(
            !self.local_onesync_big
                || self.local_onesync_extended_ids
                || self.max_clients() < MAX_BIG_CLIENTS,
            "2048 players require local_onesync_extended_ids for four initial object IDs each"
        );
        ensure!(
            !self.local_onesync
                || self.local_onesync_big
                || self.max_clients() <= MAX_LOCAL_ONESYNC_CLIENTS,
            "local_onesync max_clients must be at most {MAX_LOCAL_ONESYNC_CLIENTS}"
        );
        ensure!(
            !self.local_game || self.local_onesync || self.max_clients() <= MAX_LEGACY_CLIENTS,
            "local_game max_clients must be at most {MAX_LEGACY_CLIENTS}"
        );
        Ok(())
    }

    fn validate_resources(&self) -> Result<()> {
        ensure!(
            !self.resources_dir.to_string_lossy().trim().is_empty(),
            "resources_dir cannot be blank"
        );

        ensure!(
            self.system_resources_dir
                .as_ref()
                .is_none_or(|path| !path.to_string_lossy().trim().is_empty()),
            "system_resources_dir cannot be blank"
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
