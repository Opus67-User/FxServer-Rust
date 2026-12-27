use super::*;

#[test]
fn startup_resource_aces_require_explicit_permission_and_respect_revocation() -> Result<()> {
    use std::{ffi::OsString, fs};

    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let path = dir.join("server.toml");
    fs::write(&path, "bind = '127.0.0.1:0'\n")?;
    for resource in ["library", "untrusted", "stopped", "blocked", "revoked"] {
        let target = dir.join("resources").join(resource);
        fs::create_dir_all(&target)?;
        fs::write(
            target.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
        )?;
        fs::write(
            target.join("test.lua"),
            r#"
            local resource = GetCurrentResourceName()
            ExecuteCommand('add_ace group.probe command.' .. resource .. ' allow')
            ExecuteCommand('add_ace group.probe command.removed allow')
            ExecuteCommand('add_principal group.probe group.other')
        "#,
        )?;
    }
    let permissions = dir.join("permissions.cfg");
    fs::write(
        &permissions,
        concat!(
            "add_ace resource.library command.add_ace allow\n",
            "add_ace resource.stopped command.add_ace allow\n",
            "remove_ace resource.blocked command.add_ace deny\n",
            "add_ace resource.blocked command.add_ace allow\n",
            "add_ace resource.revoked command.add_ace allow\n",
            "remove_ace resource.revoked command.add_ace allow\n",
            "add_ace group.other inherited allow\n",
            "remove_ace GROUP.PROBE command.removed allow\n",
        ),
    )?;
    let cfg = dir.join("server.cfg");
    fs::write(
        &cfg,
        format!(
            concat!(
                "add_ace resource.blocked command.add_ace deny\n",
                "ensure library\nensure untrusted\nensure stopped\nensure blocked\nensure revoked\n",
                "stop stopped\nexec \"{}\"\n",
            ),
            permissions.display()
        ),
    )?;
    let config = ServerConfig::load_args(
        &[
            path.into_os_string(),
            OsString::from("+exec"),
            cfg.into_os_string(),
        ],
        None,
    )?;
    let runtime = ScriptRuntime::start(&ResourceCatalog::from_config(&config)?, &config)?;
    let admin = &runtime.registry.admin;
    assert!(admin.principal_allowed("group.probe", "command.library"));
    for object in [
        "command.untrusted",
        "command.stopped",
        "command.blocked",
        "command.revoked",
        "command.removed",
        "inherited",
    ] {
        assert!(!admin.principal_allowed("group.probe", object), "{object}");
    }
    let denied =
        admin.capture_console(|| admin.execute("untrusted", "add_ace group.probe runtime allow"));
    assert_eq!(denied, "Access denied for command add_ace.\n");
    assert!(!admin.principal_allowed("group.probe", "runtime"));
    Ok(())
}

#[test]
fn tick_queue_tracks_nested_timers_and_restart_order() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for name in ["first", "second", "idle"] {
        let dir = temp.path().join(name);
        std::fs::create_dir(&dir)?;
        std::fs::write(
            dir.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
        )?;
        std::fs::write(
            dir.join("test.lua"),
            r#"
            step = 0
            if GetCurrentResourceName() ~= 'idle' then
                SetTimeout(0, function()
                    step = 1
                    SetTimeout(0, function() step = 2 end)
                end)
            end
        "#,
        )?;
    }
    let mut config = ServerConfig::default();
    config.resources_dir = temp.path().to_owned();
    config.start_resources = vec!["first".into(), "second".into(), "idle".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::from_config(&config)?, &config)?;
    let lifecycle = Rc::clone(&runtime.lifecycle);
    let ready = || {
        lifecycle
            .ticks
            .borrow()
            .ready(Instant::now())
            .into_iter()
            .map(|r| r.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(ready(), ["first", "second"]);
    let idle = Rc::clone(&lifecycle.resources.borrow()[2]);
    let lua = idle.test_lua();
    lua.load("ScheduleResourceTick('first')").exec()?;
    lifecycle.stop_one("first")?;
    assert!(!lifecycle.ticks.borrow().has_requests());
    lifecycle.start_one("first", 0)?;
    assert_eq!(ready(), ["second", "first"]);
    lua.load("ScheduleResourceTick('first') ScheduleResourceTick('first')")
        .exec()?;
    assert_eq!(lifecycle.ticks.borrow_mut().take_requests().len(), 1);
    let metrics = crate::metrics::Metrics::default();
    for expected in [1, 2] {
        runtime.tick(&metrics);
        assert_eq!(
            lifecycle.resources.borrow()[0]
                .test_lua()
                .globals()
                .get::<i32>("step")?,
            expected
        );
    }
    assert!(lifecycle.ticks.borrow().deadline().is_none());
    lua.load("SetTimeout(60000, function() end)").exec()?;
    assert!(lifecycle.ticks.borrow().deadline().is_some());
    assert!(ready().is_empty());
    Ok(())
}

#[test]
fn script_globs_are_rechecked_after_a_lua_write() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let resource = temp.path().join("probe");
    std::fs::create_dir_all(resource.join("generated"))?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'writer.lua', 'generated/*'}",
    )?;
    std::fs::write(
        resource.join("writer.lua"),
        "assert(SaveResourceFile('probe','generated/created.lua','did_run=true', -1)==1)",
    )?;
    let mut config = ServerConfig::default();
    config.resources_dir = temp.path().to_owned();
    config.start_resources = vec!["probe".into()];
    let runtime = ScriptRuntime::start(&ResourceCatalog::from_config(&config)?, &config)?;
    let resources = runtime.lifecycle.resources.borrow();
    assert!(resources[0].test_lua().globals().get::<bool>("did_run")?);
    Ok(())
}

#[test]
fn refresh_reuses_only_unchanged_literal_metadata_and_keeps_provider_order() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mut config = ServerConfig::default();
    config.resources_dir = root.to_owned();
    for (name, extra) in [
        ("one", "provide 'provider'"),
        ("two", "provide 'provider'"),
        ("script", "local v='abc'\nversion(v)"),
    ] {
        std::fs::create_dir(root.join(name))?;
        std::fs::write(
            root.join(name).join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\n{extra}"),
        )?;
    }
    let catalog = ResourceCatalog::from_config(&config)?;
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    let registry = &runtime.registry;
    let provider = registry.find("provider").unwrap().0;
    let literal = registry.exact("one").unwrap();
    let script = registry.exact("script").unwrap();
    runtime.lifecycle.refresh(&config)?;
    assert!(Rc::ptr_eq(
        &registry.exact("one").unwrap().definition,
        &literal.definition
    ));
    assert!(!Rc::ptr_eq(
        &registry.exact("script").unwrap().definition,
        &script.definition
    ));
    assert_eq!(registry.find("provider").unwrap().0, provider);
    let file = root.join("one/fxmanifest.lua");
    let timestamp = file.metadata()?.modified()?;
    std::fs::write(
        &file,
        "fx_version 'cerulean'\ngame 'gta5'\nprovide 'replaced'",
    )?;
    std::fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(timestamp)?;
    runtime.lifecycle.refresh(&config)?;
    assert_eq!(&*registry.find("provider").unwrap().0, "two");
    assert_eq!(&*registry.find("replaced").unwrap().0, "one");
    std::fs::create_dir(root.join("[moved]"))?;
    std::fs::rename(root.join("one"), root.join("[moved]/one"))?;
    std::fs::remove_file(root.join("two/fxmanifest.lua"))?;
    let updated = ResourceCatalog::refreshed(&config, |name| {
        registry.exact(name).map(|r| r.definition.clone())
    })?;
    assert!(updated.resource("two").is_none());
    runtime.lifecycle.refresh(&config)?;
    assert_eq!(
        registry.exact("one").unwrap().definition.root,
        root.join("[moved]/one").canonicalize()?
    );
    Ok(())
}

#[test]
fn refresh_preserves_enumeration_and_activates_new_server_scripts() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let mut config = ServerConfig::default();
    config.resources_dir = root.to_owned();
    config.start_resources = vec!["client".into(), "exporter".into()];
    let manifest = "fx_version 'cerulean'\ngame 'gta5'\n";
    for (name, declaration) in [
        ("client", "client_script 'main.lua'"),
        ("exporter", "server_export 'GetCurrentResourceName'"),
    ] {
        let path = root.join(name);
        std::fs::create_dir(&path)?;
        std::fs::write(
            path.join("fxmanifest.lua"),
            format!("{manifest}{declaration}"),
        )?;
    }
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let resources = runtime.lifecycle.resources.borrow().clone();
    assert!(resources[0].lua.is_none());
    let lua = resources[1].test_lua();
    lua.load(
        "assert(GetNumResources()==2) first=GetResourceByFindIndex(0) assert(GetNumResources()==2)",
    )
    .exec()?;
    std::fs::create_dir(root.join("added"))?;
    std::fs::write(root.join("added/fxmanifest.lua"), manifest)?;
    std::fs::write(
        root.join("client/fxmanifest.lua"),
        format!("{manifest}server_script 'main.lua'"),
    )?;
    std::fs::write(
        root.join("client/main.lua"),
        "answer=exports.exporter:GetCurrentResourceName()",
    )?;
    runtime.lifecycle.stop_one("client")?;
    runtime.lifecycle.refresh(&config)?;
    lua.load("assert(GetResourceByFindIndex(0)==first and GetResourceByFindIndex(2)==nil) assert(GetNumResources()==3 and GetResourceByFindIndex(2)~=nil)").exec()?;
    runtime.lifecycle.start_one("client", 0)?;
    let active = runtime.lifecycle.resources.borrow();
    assert_eq!(
        active
            .last()
            .unwrap()
            .test_lua()
            .globals()
            .get::<String>("answer")?,
        "exporter"
    );
    Ok(())
}

#[test]
fn startup_wait_resumes_after_the_other_scripts_have_started() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("waiter");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'first.lua', 'second.lua'}",
    )?;
    std::fs::write(
        resource.join("first.lua"),
        "stage = 1\nWait(0)\nassert(stage == 2)\nstage = 3",
    )?;
    std::fs::write(resource.join("second.lua"), "assert(stage == 1)\nstage = 2")?;
    let mut config = ServerConfig::default();
    config.start_resources.push("waiter".into());
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let waiter = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    assert_eq!(waiter.test_lua().globals().get::<i64>("stage")?, 2);
    runtime.tick(&crate::metrics::Metrics::default());
    assert_eq!(waiter.test_lua().globals().get::<i64>("stage")?, 3);
    Ok(())
}

#[test]
fn delivers_watched_startup_writes_before_server_start_notifications() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let observer = root.join("observe");
    std::fs::create_dir(&observer)?;
    std::fs::write(
        observer.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
    )?;
    std::fs::write(
        observer.join("test.lua"),
        r#"
            GlobalState.initial = 1
            assert(GlobalState.initial == 1)
            local called, observed = 0, false
            AddStateBagChangeHandler("kept", "global", function(_, _, value)
                called = called + 1
                observed = GlobalState.kept == nil and value == 42
            end)
            GlobalState.kept = 42
            local cookie = AddStateBagChangeHandler("removed", "global", function() called = -1 end)
            GlobalState.removed = 4
            RemoveStateBagChangeHandler(cookie)
            GlobalState.other = 3
            assert(not GlobalState.kept and not GlobalState.removed and not GlobalState.other)
            AddEventHandler("onResourceStart", function()
                early = GlobalState.kept == nil and called == 0
            end)
            AddEventHandler("onServerResourceStart", function()
                ready = observed and GlobalState.kept == 42 and GlobalState.removed == 4 and GlobalState.other == 3 and called == 1
            end)
        "#,
    )?;
    let mut config = ServerConfig::default();
    config.start_resources.push("observe".into());
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    runtime.tick(&crate::metrics::Metrics::default());
    let resources = runtime.lifecycle.resources.borrow();
    resources[0]
        .test_lua()
        .load("assert(early and ready)")
        .exec()?;
    Ok(())
}

#[test]
fn configured_system_resources_follow_the_lua_lifecycle_and_reject_javascript() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let config_path = root.join("server.toml");
    std::fs::write(
        &config_path,
        "resources_dir = 'local'\nsystem_resources_dir = 'external'\nstart_resources = ['chat']",
    )?;
    let config = ServerConfig::load(&config_path)?;
    assert!(ResourceCatalog::from_config(&config).is_err());
    for (resource, manifest) in [
        ("local/chat", "server_script 'different.lua'"),
        ("citizen/system_resources/unused", ""),
        (
            "external/chat",
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        ),
        ("external/monitor", "shared_script 'shared.js'"),
        ("external/yarn", "server_script 'builder.js'"),
        (
            "external/webpack",
            "dependency 'yarn'\nserver_script 'builder.js'",
        ),
    ] {
        let resource = root.join(resource);
        std::fs::create_dir_all(&resource)?;
        std::fs::write(resource.join("fxmanifest.lua"), manifest)?;
    }
    let chat = root.join("external/chat");
    std::fs::write(chat.join("server.lua"), "runs = (runs or 0) + 1")?;
    let catalog = ResourceCatalog::from_config(&config)?;
    assert!(catalog.resource("unused").is_none());
    assert_eq!(catalog.resource("chat").unwrap().root, chat.canonicalize()?);

    let mut runtime = ScriptRuntime::start_with_state(
        &catalog,
        &config,
        crate::config::StartupState::new(&config),
        None,
        None,
        None,
    )?;
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
    assert_eq!(
        runtime.lifecycle.resources.borrow()[0]
            .test_lua()
            .globals()
            .get::<u32>("runs")?,
        1
    );
    runtime.lifecycle.resources.borrow()[0]
        .test_lua()
        .globals()
        .set("runs", 9)?;
    for input in ConsoleInput::line("refresh; restart chat") {
        runtime.registry.admin.terminal(input);
    }
    runtime.apply_commands(&config);
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
    assert_eq!(
        runtime.lifecycle.resources.borrow()[0]
            .test_lua()
            .globals()
            .get::<u32>("runs")?,
        1
    );

    for name in ["monitor", "yarn", "webpack"] {
        let error = runtime
            .lifecycle
            .start_one(name, 0)
            .err()
            .context("unexpected start")?;
        assert!(
            error
                .to_string()
                .contains("requires the JavaScript server runtime")
        );
        let (_, resource) = runtime.registry.find(name).unwrap();
        assert_eq!(resource.status.state.get().as_str(), "stopped");
    }
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["chat"]);
    for input in ConsoleInput::line("stop chat") {
        runtime.registry.admin.terminal(input);
    }
    runtime.apply_commands(&config);
    assert!(runtime.lifecycle.resources.borrow().is_empty());
    assert_eq!(
        runtime
            .registry
            .find("chat")
            .unwrap()
            .1
            .status
            .state
            .get()
            .as_str(),
        "stopped"
    );
    Ok(())
}

#[test]
fn an_export_can_answer_after_its_script_resumes_it() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, script) in [
        (
            "answers",
            r#"
exports('ask', function(value)
    local thread = coroutine.running()
    SetTimeout(0, function() coroutine.resume(thread, value) end)
    return coroutine.yield() + 1
end)
exports('fail', function()
    local thread = coroutine.running()
    SetTimeout(0, function() coroutine.resume(thread) end)
    coroutine.yield()
    error('late failure')
end)
"#,
        ),
        (
            "asks",
            r#"
CreateThread(function()
    assert(exports.answers:ask(41) == 42)
    assert(not pcall(function() return exports.answers:fail() + 1 end))
    fixture_verified = true
end)
"#,
        ),
    ] {
        let resource = root.path().join(name);
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.lua'",
        )?;
        std::fs::write(resource.join("main.lua"), script)?;
    }
    let mut config = ServerConfig::default();
    config.resources_dir = root.path().to_owned();
    config.start_resources = vec!["answers".into(), "asks".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::from_config(&config)?, &config)?;
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        runtime.tick(&metrics);
    }
    let resources = runtime.lifecycle.resources.borrow();
    assert!(
        resources[1]
            .test_lua()
            .globals()
            .get::<bool>("fixture_verified")?
    );
    Ok(())
}

#[test]
fn export_failures_after_a_wait_reach_the_caller_with_their_reason() -> Result<()> {
    use std::fs;

    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (name, script) in [
        (
            "provider",
            "exports('late', function() Wait(0) error('reason') end)\nexports('early', function() error('hidden') end)",
        ),
        (
            "caller",
            r#"
CreateThread(function()
    local _, late = pcall(function() return exports.provider:late() end)
    local _, early = pcall(function() return exports.provider:early() end)
    result = late .. early
end)
"#,
        ),
    ] {
        fs::create_dir_all(root.join(name))?;
        fs::write(
            root.join(name).join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        fs::write(root.join(name).join("server.lua"), script)?;
    }
    let mut config = ServerConfig::default();
    config.start_resources = vec!["provider".into(), "caller".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    let caller = Rc::clone(&runtime.lifecycle.resources.borrow()[1]);
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..20 {
        runtime.tick(&metrics);
        let result: Option<String> = caller.test_lua().globals().get("result")?;
        if let Some(result) = result {
            assert!(result.contains("`late` in resource `provider`:\n  citizen:/scripting/lua/scheduler.lua:580: ^1SCRIPT ERROR: @provider/server.lua:1: reason^7\n  ^3> ref^7 (^5@provider/server.lua^7:1)\n"), "{result}");
            assert!(
                result.contains("`early` in resource `provider`:\n  nil\n^5 ---"),
                "{result}"
            );
            return Ok(());
        }
    }
    anyhow::bail!("the export error did not arrive")
}

fn stock_records(fixture: &str, peer: &str, probe: &str, done: &str) -> Result<Vec<String>> {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(fixture);
    let catalog = ResourceCatalog::discover(&fixture)?;
    let mut config = ServerConfig::default();
    config.start_resources.extend([peer.into(), probe.into()]);
    let mut runtime = ScriptRuntime::start(&catalog, &config)?;
    let lifecycle = Rc::clone(&runtime.lifecycle);
    let metrics = crate::metrics::Metrics::default();
    let records = || -> Result<Vec<String>> {
        let resources = lifecycle.resources.borrow();
        let probe = resources
            .iter()
            .find(|resource| resource.name.as_ref() == probe)
            .context("probe did not start")?;
        Ok(probe.test_lua().globals().get("records")?)
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !records()?.iter().any(|line| line.starts_with(done)) {
        ensure!(Instant::now() < deadline, "probe did not finish");
        runtime.tick(&metrics);
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut records = records()?;
    records.sort();
    Ok(records)
}

#[test]
fn call_stacks_match_stock_in_every_kind_of_callback() -> Result<()> {
    let records = stock_records("lua_stack", "stack_peer", "stack_probe", "CHECK|DONE|")?;
    let stock: Vec<_> = include_str!("../../../tests/fixtures/lua_stack/stock.txt")
        .lines()
        .collect();
    assert_eq!(records, stock);
    Ok(())
}

#[test]
fn script_runtime_matches_stock() -> Result<()> {
    let records = stock_records("lua_runtime", "runtime_peer", "runtime_probe", "CHECK|gi|")?;
    let stock = include_str!("../../../tests/fixtures/lua_runtime/stock.txt").lines();
    let missing: Vec<_> = stock
        .clone()
        .filter(|line| !records.iter().any(|record| record == line))
        .collect();
    assert!(missing.is_empty(), "stock only: {missing:#?}");
    assert_eq!(records.len(), stock.count());
    Ok(())
}
