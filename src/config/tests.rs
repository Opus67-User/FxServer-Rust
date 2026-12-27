use super::*;
use anyhow::Result;
use std::{fs, path::Path};

#[test]
fn resolves_resources_relative_to_the_configuration() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("server.toml");
    fs::write(&path, "bind = '127.0.0.1:0'\nresources_dir = 'content'")?;

    let config = ServerConfig::load(&path)?;

    assert_eq!(config.bind.port(), 0);
    assert_eq!(config.resources_dir, directory.path().join("content"));
    assert_eq!(config.hostname, "default FXServer");
    assert_eq!(config.max_clients(), 30);
    let convars = config.startup_convars();
    assert!(!convars.contains_key("gametype"));
    assert!(!convars.contains_key("mapname"));
    Ok(())
}

#[test]
fn accepts_the_retired_builtin_resources_setting() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("server.toml");
    fs::write(&path, "local_game = true\nlocal_builtin_resources = false")?;
    assert!(ServerConfig::load(&path)?.local_game);
    Ok(())
}

#[test]
fn configures_the_local_onesync_preset_for_the_3889_executable() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("server.local-onesync.toml");
    let config = ServerConfig::load(&path)?;
    assert!(config.local_onesync);
    assert!(config.local_onesync_population);
    assert!(config.onesync_settings().unwrap().extended_ids);
    assert_eq!(config.startup_convars()["onesync"], "on");
    assert!(config.bind.ip().is_loopback());
    assert_eq!(config.max_clients(), MAX_LOCAL_ONESYNC_CLIENTS);
    assert_eq!(
        config.onesync_dictionary.as_deref(),
        Some(
            path.parent()
                .unwrap()
                .join("onesync-dictionary.bin")
                .as_path()
        )
    );
    let convars = config.startup_convars();
    assert_eq!(convars["onesync_enabled"], "true");
    assert_eq!(convars["onesync_population"], "true");
    assert_eq!(convars["sv_defaultgamebuild"], "3889");
    assert_eq!(convars["sv_enforcegamebuild"], "3889");
    assert_eq!(convars["sv_replaceexetoswitchbuilds"], "false");
    Ok(())
}

#[test]
fn preserves_explicit_local_onesync_build_settings() -> Result<()> {
    let config: ServerConfig = toml::from_str(
        "local_game = true\nlocal_onesync = true\nonesync_dictionary = 'dictionary.bin'\n[convars]\nsv_defaultGameBuild = ''\nsv_enforceGameBuild = '3258'\nsv_replaceExeToSwitchBuilds = 'true'",
    )?;
    let convars = config.startup_convars();
    assert_eq!(convars["onesync_enabled"], "true");
    assert_eq!(convars["sv_defaultgamebuild"], "");
    assert_eq!(convars["sv_enforcegamebuild"], "3258");
    assert_eq!(convars["sv_replaceexetoswitchbuilds"], "true");
    Ok(())
}

#[test]
fn opts_into_extended_ids_without_changing_the_local_session_limit() -> Result<()> {
    let config: ServerConfig = toml::from_str(
        "local_game = true\nlocal_onesync = true\nlocal_onesync_extended_ids = true\nonesync_dictionary = 'dictionary.bin'\nmax_clients = 55",
    )?;
    config.validate()?;
    let settings = config.onesync_settings().unwrap();
    assert!(settings.extended_ids);
    assert!(!settings.population);
    assert_eq!(config.max_clients(), MAX_LOCAL_ONESYNC_CLIENTS);
    Ok(())
}

#[test]
fn local_onesync_mode_tracks_the_enabled_transport() -> Result<()> {
    for (enabled, big, mode) in [
        (false, false, "off"),
        (true, false, "legacy"),
        (true, true, "on"),
    ] {
        let config: ServerConfig = toml::from_str(&format!(
            "local_game = true\nlocal_onesync = {enabled}\nlocal_onesync_big = {big}\nonesync_dictionary = 'dictionary.bin'"
        ))?;
        config.validate()?;
        assert_eq!(config.startup_convars()["onesync"], mode);
        assert_eq!(
            config.startup_convars()["onesync_enableinfinity"],
            big.to_string()
        );
    }
    Ok(())
}

#[test]
fn big_mode_capacity_and_id_width_are_independent() -> Result<()> {
    for (capacity, extended, allowed) in [
        (1000, false, true),
        (1000, true, true),
        (2048, false, false),
        (2048, true, true),
        (2049, true, false),
    ] {
        let config: ServerConfig = toml::from_str(&format!(
            "local_game = true\nlocal_onesync = true\nlocal_onesync_big = true\nlocal_onesync_extended_ids = {extended}\nonesync_dictionary = 'dictionary.bin'\nmax_clients = {capacity}"
        ))?;
        assert_eq!(config.validate().is_ok(), allowed);
        assert!(config.onesync_settings().unwrap().big);
        assert_eq!(config.startup_convars()["onesync_big"], "true");
    }
    Ok(())
}

#[test]
fn rejects_invalid_settings() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("server.toml");

    for (contents, field) in [
        (
            "[node_versions]\n'22' = 'relative'",
            "node_versions requires node_executable",
        ),
        (
            "local_oxmysql = true",
            "local_oxmysql requires node_executable",
        ),
        (
            "local_game = true\nbind = '0.0.0.0:30120'",
            "local_game requires a loopback bind address",
        ),
        (
            "local_game = true\nmax_clients = 33",
            "local_game max_clients must be at most",
        ),
        (
            "local_onesync_big = true",
            "local_onesync_big requires local_onesync",
        ),
        ("local_onesync = true", "local_onesync requires local_game"),
        (
            "local_game = true\nlocal_onesync = true\nonesync_dictionary = 'dictionary.bin'\nmax_clients = 56",
            "local_onesync max_clients must be at most",
        ),
        (
            "local_onesync_population = true",
            "local_onesync_population requires local_onesync",
        ),
        (
            "local_onesync_extended_ids = true",
            "local_onesync_extended_ids requires local_onesync",
        ),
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

#[test]
fn redm_onesync_needs_big_mode_and_short_object_ids() -> Result<()> {
    for (big, extended, valid) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let config: ServerConfig = toml::from_str(&format!(
            "local_game = true\nlocal_onesync = true\nlocal_onesync_big = {big}\nlocal_onesync_extended_ids = {extended}\nonesync_dictionary = 'dictionary.bin'\n[convars]\ngamename = 'rdr3'"
        ))?;
        let result = config.validate();
        assert_eq!(result.is_ok(), valid, "{result:?}");
        if let Err(error) = result {
            assert!(error.to_string().contains("RedM OneSync needs"));
        }
    }
    Ok(())
}
