use std::fs;

use super::*;

#[test]
fn fog_of_war_defaults_off_and_accepts_cfg_and_runtime_booleans() -> Result<()> {
    let mut config = ServerConfig::default();
    assert_eq!(config.startup_convars()["sv_enablefogofwar"], "false");
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("server.cfg"), "set sv_enableFogOfWar 1")?;
    configure(
        &mut config,
        &["+exec", "server.cfg"].map(OsString::from),
        root.path(),
    )?;
    let state = StartupState::new(&config);
    assert_eq!(
        StartupState::read(&state).text_convar("sv_enablefogofwar"),
        "true"
    );
    for action in StartupCommand::flatten(&config.startup_commands) {
        action.apply(&state);
    }
    let mut state = StartupState::write(&state);
    assert_eq!(state.text_convar("sv_enableFogOfWar"), "true");
    state.set_convar(b"sv_enablefogofwar", b"0");
    assert_eq!(state.text_convar("sv_enableFogOfWar"), "false");
    Ok(())
}

#[test]
fn set_value_can_also_start_an_exec_command() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("first file.cfg"),
        "set first_marker loaded",
    )?;
    fs::write(root.path().join("end.cfg"), "set last_marker loaded")?;
    let arguments = [
        "+set",
        "probe",
        "+exec",
        "first file.cfg",
        "+exec",
        "end.cfg",
    ]
    .map(OsString::from);
    let mut config = ServerConfig::default();
    configure(&mut config, &arguments, root.path())?;
    let state = StartupState::new(&config);
    for command in StartupCommand::flatten(&config.startup_commands) {
        assert!(command.apply(&state).is_none());
    }
    let state = StartupState::read(&state);
    assert_eq!(state.text_convar("probe"), "+exec");
    assert_eq!(state.text_convar("first_marker"), "loaded");
    assert_eq!(state.text_convar("last_marker"), "loaded");
    Ok(())
}

#[test]
fn nested_cfg_keeps_multiline_json_as_one_convar_argument() -> Result<()> {
    let root = tempfile::tempdir()?;
    let items = "[\r\n  [\"cola\", 1, 1],\r\n  [\"money # // ;\", 1, 50]\r\n]";
    let options = "{\n  \"items\": [\"x\", \"y\"]\n}";
    fs::write(
        root.path().join("server.cfg"),
        "exec ox.cfg\nensure inventory",
    )?;
    fs::write(
        root.path().join("ox.cfg"),
        format!(
            "# note; skip\nset inventory:loot {items}; setr options {options} // ; skip\rset after true"
        ),
    )?;
    let mut config = ServerConfig::default();
    configure(
        &mut config,
        &["+exec", "server.cfg"].map(OsString::from),
        root.path(),
    )?;
    assert_eq!(config.convars["inventory:loot"], items);
    assert_eq!(config.convars["options"], options);
    assert_eq!(config.convars["after"], "true");
    assert_eq!(StartupCommand::flatten(&config.startup_commands).len(), 4);
    let state = StartupState::new(&config);
    for action in StartupCommand::flatten(&config.startup_commands) {
        action.apply(&state);
    }
    let state = StartupState::read(&state);
    assert_eq!(state.text_convar("inventory:loot"), items);
    assert_eq!(state.text_convar("options"), options);
    Ok(())
}

#[test]
fn malformed_cfg_lines_do_not_consume_following_commands() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("broken.cfg"),
        b"set first [\nset second \"unfinished\nset invalid \xff; set skipped true\nensure [ox]\nset last ok",
    )?;
    let mut config = ServerConfig::default();
    configure(
        &mut config,
        &["+exec", "broken.cfg"].map(OsString::from),
        root.path(),
    )?;
    assert_eq!(config.convars["first"], "[");
    assert_eq!(config.convars["second"], "unfinished");
    assert_eq!(config.convars["last"], "ok");
    assert!(!config.convars.contains_key("skipped"));
    assert_eq!(StartupCommand::flatten(&config.startup_commands).len(), 4);
    Ok(())
}

#[test]
fn line_comments_end_command_splitting_without_changing_quoted_values() {
    for comment in [
        "# setup; visszaallitas: old",
        "// setup; visszaallitas: old",
    ] {
        assert!(ConsoleInput::line(comment).next().is_none());
        let line = format!("echo \"#1; //2\"; echo https://example.test/a#b {comment}");
        let commands = ConsoleInput::line(&line).collect::<Vec<_>>();
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].args, ["#1; //2"]);
        assert_eq!(commands[1].args, ["https://example.test/a#b"]);
    }
}

#[test]
fn exec_aliases_share_the_read_budget_and_replay_each_command_in_order() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut large = b"ensure from_file\n#".to_vec();
    large.resize(950 * 1024, b'a');
    fs::write(root.path().join("large.cfg"), &large)?;
    let mut arguments = Vec::new();
    let mut expected = Vec::new();
    for i in 0..9 {
        let alias = format!("{}large.cfg", "./".repeat(i));
        arguments.extend(["+ensure", &i.to_string(), "+exec", &alias].map(OsString::from));
        expected.extend([i.to_string(), "from_file".to_owned()]);
    }
    let mut config = ServerConfig::default();
    configure(&mut config, &arguments, root.path())?;
    let actual: Vec<_> = StartupCommand::flatten(&config.startup_commands)
        .into_iter()
        .map(|command| match command {
            StartupCommand::Console(input) if input.name == "ensure" => input.args[0].as_str(),
            _ => panic!("unexpected command"),
        })
        .collect();
    assert_eq!(actual, expected);
    fs::write(root.path().join("large.cfg"), "exec ./large.cfg")?;
    let error = configure(&mut config, &arguments, root.path()).unwrap_err();
    assert!(error.to_string().contains("cyclic exec"));
    Ok(())
}

#[test]
fn exec_budget_still_limits_distinct_files_and_single_large_inputs() -> Result<()> {
    let root = tempfile::tempdir()?;
    let data = vec![b' '; MAX_FILE_BYTES as usize + 1];
    let mut arguments = Vec::new();
    let mut config = ServerConfig::default();
    for i in 0..9 {
        let name = format!("{i}.cfg");
        fs::write(root.path().join(&name), &data[..950 * 1024])?;
        arguments.extend(["+exec", &name].map(OsString::from));
    }
    let error = configure(&mut config, &arguments, root.path()).unwrap_err();
    assert!(error.to_string().contains("byte limit exceeded: 8.cfg"));
    fs::write(root.path().join("0.cfg"), data)?;
    let error = configure(&mut config, &arguments[..2], root.path()).unwrap_err();
    assert!(error.to_string().contains("byte limit exceeded: 0.cfg"));
    Ok(())
}

#[test]
fn exec_resource_cfg_replays_nested_commands_before_start() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resources = root.path().join("custom");
    let menu = resources.join("[scripts]/vMenu.Enhanced");
    fs::create_dir_all(menu.join("config"))?;
    fs::write(
        menu.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'",
    )?;
    fs::write(
        root.path().join("server.cfg"),
        "exec \"@vMenu.Enhanced/config/configuration.cfg\"\nensure vMenu.Enhanced",
    )?;
    fs::write(
        menu.join("config/configuration.cfg"),
        "setr menu_enabled true\nexec @vMenu.Enhanced/config/permissions.cfg",
    )?;
    fs::write(
        menu.join("config/permissions.cfg"),
        "add_ace group.admin menu.use allow",
    )?;
    let mut config = ServerConfig {
        resources_dir: resources,
        ..Default::default()
    };
    let args = ["+exec", "server.cfg"].map(OsString::from);
    configure(&mut config, &args, root.path())?;
    assert_eq!(config.convars["menu_enabled"], "true");
    assert!(
        matches!(StartupCommand::flatten(&config.startup_commands).as_slice(), [
        StartupCommand::Set {mode: ConvarMode::Replicated, ..},
        StartupCommand::Console(ace),
        StartupCommand::Console(start)
    ] if ace.name == "add_ace" && start.name == "ensure")
    );
    fs::write(
        menu.join("config/permissions.cfg"),
        "exec @vMenu.Enhanced/config/./configuration.cfg",
    )?;
    assert!(
        configure(&mut config, &args, root.path())
            .unwrap_err()
            .to_string()
            .contains("cyclic exec")
    );
    Ok(())
}

#[test]
fn missing_and_nonlocal_resource_configs_are_not_executed() -> Result<()> {
    let root = tempfile::tempdir()?;
    let menu = root.path().join("menu");
    fs::create_dir(&menu)?;
    fs::write(menu.join("fxmanifest.lua"), "game 'gta5'")?;
    fs::write(root.path().join("outside.cfg"), "set escaped true")?;
    fs::write(menu.join(".fxap"), "set escaped true")?;
    let mut config = ServerConfig {
        resources_dir: root.path().into(),
        ..Default::default()
    };
    configure(
        &mut config,
        &["+exec", "outside.cfg", "+exec", "@menu/../outside.cfg"].map(OsString::from),
        root.path(),
    )?;
    assert!(matches!(
        StartupCommand::flatten(&config.startup_commands).as_slice(),
        [StartupCommand::Set { .. }, StartupCommand::Notice { message, .. }]
            if message == "No such config file: @menu/../outside.cfg"
    ));
    for path in [
        "@missing/file.cfg",
        "@menu/missing.cfg",
        "@menu",
        "@menu/../outside.cfg",
        "@menu//outside.cfg",
        "@menu/.fxap",
    ] {
        configure(
            &mut config,
            &["+exec", path].map(OsString::from),
            root.path(),
        )?;
        assert!(
            matches!(StartupCommand::flatten(&config.startup_commands).as_slice(), [StartupCommand::Notice { message, .. }] if message == &format!("No such config file: {path}"))
        );
    }
    Ok(())
}

#[test]
fn multicast_dns_is_a_plain_boolean_before_and_after_cfg_replay() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (commands, expected) in [
        ("", "true"),
        ("sv_registerMulticastDns false", "false"),
        ("SV_REGISTERMULTICASTDNS 0", "false"),
        ("set sv_registerMulticastDns off", "false"),
        (
            "sv_registerMulticastDns false\nsv_registerMulticastDns 1",
            "true",
        ),
        (
            "set sv_registerMulticastDns 0\nsv_registerMulticastDns TRUE",
            "true",
        ),
    ] {
        fs::write(root.path().join("server.cfg"), commands)?;
        let mut config = ServerConfig::default();
        configure(
            &mut config,
            &["+exec", "server.cfg"].map(OsString::from),
            root.path(),
        )?;
        let state = StartupState::new(&config);
        assert_eq!(
            StartupState::read(&state).text_convar("sv_registerMulticastDns"),
            expected
        );
        for command in StartupCommand::flatten(&config.startup_commands) {
            assert!(command.apply(&state).is_none());
        }
        let state = StartupState::read(&state);
        assert_eq!(state.text_convar("sv_registerMulticastDns"), expected);
        for vars in [state.server_info(), state.replicated_convars()] {
            assert!(
                !vars
                    .keys()
                    .any(|name| name.eq_ignore_ascii_case("sv_registerMulticastDns"))
            );
        }
    }
    Ok(())
}

#[test]
fn external_profile_applies_cfg_and_the_database_connection() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    fs::write(
        path.join(if cfg!(windows) { "node.exe" } else { "node" }),
        "",
    )?;
    fs::write(
        path.join("server.cfg"),
        "endpoint_add_tcp 0.0.0.0:30120\nendpoint_add_udp 0.0.0.0:30120\nsv_filterRequestControl 2\nexec sql.cfg\n",
    )?;
    fs::write(
        path.join("sql.cfg"),
        "set mysql_connection_string \"mysql://user:private_test@localhost/schema\"\n",
    )?;
    let mut defaults = ServerConfig::default();
    defaults.portable_profile(path, true, true)?;
    configure(
        &mut defaults,
        &["+exec", "server.cfg"].map(OsString::from),
        path,
    )?;
    assert_eq!(defaults.startup_convars()["sv_statebagstrictmode"], "true");
    assert_eq!(
        defaults.startup_convars()["sv_protectserverentities"],
        "true"
    );
    let settings = defaults.onesync_settings().unwrap();
    assert!(settings.big && settings.extended_ids && settings.population);
    fs::write(path.join("network-mode.txt"), "online")?;
    fs::write(
        path.join("sql.cfg"),
        "set sv_stateBagStrictMode false\nset sv_protectServerEntities false\nset mysql_connection_string \"mysql://user:private_test@localhost/schema\"\n",
    )?;
    let mut online = ServerConfig::default();
    online.portable_profile(path, true, true)?;
    configure(
        &mut online,
        &["+exec", "server.cfg"].map(OsString::from),
        path,
    )?;
    assert_eq!(online.startup_convars()["sv_statebagstrictmode"], "false");
    assert_eq!(
        online.startup_convars()["sv_protectserverentities"],
        "false"
    );
    assert!(online.bind.ip().is_unspecified());
    assert!(online.tcp_endpoints[0].ip().is_unspecified());
    assert!(online.udp_endpoints[0].ip().is_unspecified());
    assert_eq!(online.startup_convars()["sv_lan"], "false");
    assert_eq!(
        online.startup_convars()["sv_master1"],
        crate::server::PUBLIC_LIST
    );
    let mut unlisted = ServerConfig::default();
    unlisted.portable_profile(path, true, true)?;
    let arguments = ["+sv_master1", "", "+exec", "server.cfg"].map(OsString::from);
    configure(&mut unlisted, &arguments, path)?;
    assert_eq!(unlisted.startup_convars()["sv_master1"], "");
    fs::write(path.join("network-mode.txt"), "local")?;
    for mode in ["on", "legacy", "off"] {
        let mut config = ServerConfig::default();
        config.portable_profile(path, true, true)?;
        configure(
            &mut config,
            &["+set", "onesync", mode, "+exec", "server.cfg"].map(OsString::from),
            path,
        )?;
        assert_eq!(config.local_onesync, mode != "off");
        assert_eq!(config.startup_convars()["onesync"], mode);
        assert!(!config.convars.contains_key("sv_master1"));
        assert!(config.tcp_endpoints[0].ip().is_loopback());
        assert!(config.udp_endpoints[0].ip().is_loopback());
        let state = StartupState::new(&config);
        for command in StartupCommand::flatten(&config.startup_commands) {
            assert!(command.apply(&state).is_none());
        }
        let state = StartupState::read(&state);
        assert_eq!(state.text_convar("sv_filterRequestControl"), "2");
        assert_eq!(
            state.script_convar("esx_multicharacter", b"mysql_connection_string"),
            Some(b"mysql://user:private_test@localhost/schema".as_slice())
        );
        assert!(!state.server_info().contains_key("mysql_connection_string"));
    }
    Ok(())
}

#[test]
fn only_permitted_scripts_read_a_restricted_database_connection() -> Result<()> {
    let connection = "Server=db.example;User ID=user;Password=private;Initial Catalog=esx";
    let root = tempfile::tempdir()?;
    let mut config = ServerConfig::default();
    let arguments = ["+set", "mysql_connection_string", connection].map(OsString::from);
    configure(&mut config, &arguments, root.path())?;
    let state = StartupState::new(&config);
    let mut state = StartupState::write(&state);
    let read = |state: &StartupState, resource| {
        state
            .script_convar(resource, b"MYSQL_CONNECTION_STRING")
            .map(<[u8]>::to_vec)
    };
    assert_eq!(read(&state, "other"), Some(connection.into()));
    state.grant_convar_read("allowed", b"mysql_connection_string");
    assert_eq!(read(&state, "allowed"), Some(connection.into()));
    assert_eq!(read(&state, "other"), None);
    Ok(())
}

#[test]
fn portable_toml_keeps_user_defaults_and_honours_explicit_cfg_overrides() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let executable = root.join("custom-node.exe");
    fs::write(&executable, [])?;
    let mut config = ServerConfig {
        local_game: true,
        local_voice: false,
        local_onesync: true,
        local_onesync_population: false,
        onesync_dictionary: Some(root.join("dict.bin")),
        node_executable: Some(executable.clone()),
        ..Default::default()
    };
    config
        .node_module_sha256
        .insert("oxmysql".into(), "a".repeat(64));
    config.portable_profile(root, false, false)?;
    configure(
        &mut config,
        &["+set", "sv_hostname", "Local"].map(OsString::from),
        root,
    )?;
    assert!(!config.local_voice);
    assert!(config.local_onesync);
    assert!(!config.local_onesync_population);
    assert_eq!(config.node_executable, Some(executable));
    assert!(config.start_resources.is_empty());
    fs::write(
        root.join("server.cfg"),
        concat!(
            "sv_master1 \"\"\nsv_registerMulticastDns false\nsv_maxclients 64\n",
            "onesync on\nset onesync_population true\nset mysql_connection_string \"private-dsn\"\n"
        ),
    )?;
    configure(
        &mut config,
        &["+exec", "server.cfg"].map(OsString::from),
        root,
    )?;
    assert_eq!(config.max_clients(), 64);
    assert!(config.local_onesync_big && config.local_onesync_extended_ids);
    assert!(config.local_onesync_population);
    assert_eq!(config.node_module_sha256["oxmysql"], "a".repeat(64));
    assert_eq!(config.convars["sv_master1"], "");
    assert_eq!(config.convars["sv_registermulticastdns"], "false");
    assert_eq!(config.convars["mysql_connection_string"], "private-dsn");
    Ok(())
}

#[test]
fn escrow_uses_only_the_last_private_cfg_license_without_replay() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("server.cfg"),
        "sets SV_LICENSEKEY ignored_private_fixture\nexec inner.cfg\n",
    )?;
    fs::write(
        root.path().join("inner.cfg"),
        "sv_licenseKey \"last_private_fixture\"\nset sample ok\n",
    )?;
    let mut config = ServerConfig::default();
    let mut key = zeroize::Zeroizing::new(String::new());
    configure_with_license(
        &mut config,
        &["+exec", "server.cfg"].map(OsString::from),
        root.path(),
        Some(&mut key),
    )?;
    assert_eq!(key.as_str(), "last_private_fixture");
    assert!(!format!("{config:?}").contains("private_fixture"));
    assert!(!config.startup_convars().contains_key("sv_licensekey"));
    for args in [
        vec!["+set", "SV_LICENSEKEY", "+private_fixture"],
        vec!["+sv_licenseKey", "private_fixture"],
    ] {
        let args = args.into_iter().map(OsString::from).collect::<Vec<_>>();
        let error = configure_with_license(&mut config, &args, root.path(), Some(&mut key))
            .expect_err("credentials in process arguments should be rejected");
        assert!(!format!("{error:#}").contains("private_fixture"));
    }
    Ok(())
}

#[test]
fn license_settings_warn_without_replaying_secrets() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("server.cfg"),
        "set sv_licenseKey private_fixture",
    )?;
    for args in [
        vec!["+exec", "server.cfg"],
        vec!["+set", "SV_LICENSEKEY", "+private_fixture"],
        vec!["+sv_licenseKey", "private_fixture"],
    ] {
        let mut config = ServerConfig::default();
        let args = args.into_iter().map(OsString::from).collect::<Vec<_>>();
        configure(&mut config, &args, root.path())?;
        assert!(!format!("{config:?}").contains("private_fixture"));
        assert!(matches!(
            StartupCommand::flatten(&config.startup_commands).as_slice(),
            [StartupCommand::Notice { message, early: false }] if message.contains("svadhesive")
        ));
    }
    Ok(())
}

#[test]
fn resolves_cli_sets_before_cfg_and_ignores_private_convars() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("server.cfg"),
        "set value cfg\nsets rcon_password should_not_be_exposed\nsv_licenseKey should_not_be_exposed\n",
    )?;
    let mut config = ServerConfig::default();
    let arguments = [
        "+exec",
        "server.cfg",
        "+set",
        "value",
        "cli",
        "+set",
        "Steam_webApiKey",
        "+should_not_be_exposed",
    ]
    .map(OsString::from);
    configure(&mut config, &arguments, root.path())?;
    assert!(!format!("{config:?}").contains("should_not_be_exposed"));
    let state = StartupState::new(&config);
    assert_eq!(StartupState::read(&state).text_convar("value"), "cfg");
    for command in StartupCommand::flatten(&config.startup_commands) {
        assert!(command.apply(&state).is_none());
    }
    let state = StartupState::read(&state);
    for name in ["rcon_password", "sv_licenseKey", "steam_webApiKey"] {
        assert!(state.convar(name.as_bytes()).is_none());
        assert!(!state.server_info().contains_key(name));
    }
    Ok(())
}

#[test]
fn rejects_cyclic_exec_without_starting_resources() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("a.cfg"), "ensure probe\nexec b.cfg")?;
    fs::write(root.path().join("b.cfg"), "exec ./a.cfg")?;
    let mut config = ServerConfig::default();
    let args = ["+exec", "a.cfg"].map(OsString::from);
    let error = configure(&mut config, &args, root.path()).unwrap_err();
    assert!(error.to_string().contains("cyclic exec"));
    assert!(config.startup_commands.is_empty());
    Ok(())
}

#[test]
fn loads_cli_only_without_requiring_toml() -> Result<()> {
    let arguments = [
        "+set",
        "sv_hostname",
        "CLI server",
        "+set",
        "sv_maxclients",
        "8",
        "+set",
        "resources_useSystemChat",
        "0",
    ]
    .map(OsString::from);
    let config = ServerConfig::load_args(&arguments, None)?;
    assert!(config.server_root.is_absolute());
    assert_eq!(config.resources_dir, config.server_root.join("resources"));
    assert_eq!(config.max_clients(), 8);
    assert!(!config.use_system_chat());
    assert_eq!(config.startup_convars()["sv_hostname"], "CLI server");
    Ok(())
}

#[test]
fn txadmin_child_hides_monitor_credentials() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut config = ServerConfig::default();
    let args = [
        "+set",
        "sv_allowlistInstructions",
        "",
        "+sets",
        "txAdmin-version",
        "8.1.2",
        "+set",
        "txAdmin-luaComHost",
        "127.0.0.1:40120",
        "+set",
        "txAdmin-luaComToken",
        "test-token",
        "+set",
        "txAdminServerMode",
        "true",
    ]
    .map(OsString::from);
    configure(&mut config, &args, root.path())?;
    let vars = config.startup_convars();
    assert_eq!(vars["txadminservermode"], "true");
    assert_eq!(vars["sv_allowlistinstructions"], "");
    assert!(matches!(
        StartupCommand::flatten(&config.startup_commands).as_slice(),
        [StartupCommand::Set { name, value, .. }]
            if name.eq_ignore_ascii_case("txadmin-version") && value == "8.1.2"
    ));
    assert!(!vars.contains_key("txadmin-luacomtoken"));
    assert!(config.txadmin.is_some());
    assert!(!format!("{config:?}").contains("test-token"));
    Ok(())
}

#[test]
fn tebex_secret_stays_out_of_convars_and_replay() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("server.toml");
    fs::create_dir(root.path().join("resources"))?;
    fs::write(&path, "[convars]\nsv_tebexSecret = 'toml-fixture'")?;
    let mut config = ServerConfig::load(&path)?;
    assert_eq!(config.tebex.0.as_str(), "toml-fixture");
    fs::write(
        root.path().join("server.cfg"),
        "seta sv_tebexSecret cfg-fixture",
    )?;
    configure(
        &mut config,
        &["+exec".into(), "server.cfg".into()],
        root.path(),
    )?;
    assert_eq!(config.tebex.0.as_str(), "cfg-fixture");
    assert!(!config.startup_convars().contains_key("sv_tebexsecret"));
    assert!(!format!("{config:?}").contains("-fixture"));
    Ok(())
}
