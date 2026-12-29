use super::*;

fn fixture_records(fixture: &str, startup: &str) -> Result<(ScriptRuntime, Vec<String>)> {
    let temp = tempfile::tempdir()?;
    let cfg = temp.path().join("server.cfg");
    std::fs::write(&cfg, startup)?;
    let toml = temp.path().join("server.toml");
    let resources = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(fixture);
    std::fs::write(
        &toml,
        format!(
            "bind = '127.0.0.1:0'\nresources_dir = '{}'\n",
            resources.display()
        ),
    )?;
    let arguments = [toml.into_os_string(), "+exec".into(), cfg.into_os_string()];
    let config = ServerConfig::load_args(&arguments, None)?;
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::from_config(&config)?, &config)?;
    let globals = runtime
        .lifecycle
        .resources
        .borrow()
        .iter()
        .map(|resource| resource.test_lua().globals())
        .find(|globals| globals.contains_key("records").unwrap_or(false))
        .context("no resource keeps records")?;
    let metrics = crate::metrics::Metrics::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let records: Vec<String> = globals.get("records")?;
        if records.last().is_some_and(|last| last.contains("done")) {
            return Ok((runtime, records));
        }
        anyhow::ensure!(Instant::now() < deadline, "unfinished: {records:#?}");
        runtime.tick(&metrics);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn loading_resources_have_the_rights_of_whoever_started_them() -> Result<()> {
    let (runtime, records) = fixture_records(
        "resource_rights",
        "ensure rights_probe\nensure rights_peer\n",
    )?;
    for moment in ["load", "resource_start", "peer_load"] {
        assert!(
            records.contains(&format!("CHECK|{moment}|1 1 1 1 1 false")),
            "{records:#?}"
        );
    }
    for moment in [
        "server_resource_start",
        "thread",
        "timeout",
        "peer_thread",
        "wait",
    ] {
        let denied = format!("CHECK|{moment}|false false none false false false");
        assert!(records.contains(&denied), "{records:#?}");
    }
    assert_eq!(records.len(), 9);
    let granted = runtime.registry.node_permissions("rights_probe");
    assert!(granted.worker && !granted.csharp);
    let admin = &runtime.registry.admin;
    let denied = admin.capture_console(|| admin.execute("rights_peer", "add_ace group.a b allow"));
    assert_eq!(denied, "Access denied for command add_ace.\n");
    Ok(())
}

#[test]
fn resource_commands_from_scripts_finish_before_the_call_returns() -> Result<()> {
    let (_, records) = fixture_records(
        "resource_commands",
        "add_ace resource.caller command allow\nensure caller\n",
    )?;
    assert_eq!(
        records,
        [
            "load caller",
            "ensure target started",
            "stop started",
            "load caller",
            "ensure target started",
            "stop started",
            "stop target stopped",
            "load caller",
            "start target started",
            "start target started",
            "stop started",
            "load caller",
            "restart target started",
            "nested started",
            "refresh started",
            "stop missing started",
            "stop started",
            "stop target stopped",
            "done nil",
        ]
    );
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
            .ready(Instant::now(), u64::MAX)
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
    runtime.lifecycle.refresh(false)?;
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
    runtime.lifecycle.refresh(false)?;
    assert_eq!(&*registry.find("provider").unwrap().0, "two");
    assert_eq!(&*registry.find("replaced").unwrap().0, "one");
    std::fs::create_dir(root.join("[moved]"))?;
    std::fs::rename(root.join("one"), root.join("[moved]/one"))?;
    std::fs::remove_file(root.join("two/fxmanifest.lua"))?;
    let updated =
        ResourceCatalog::refreshed(&crate::resources::ResourceSources::new(&config), |name| {
            registry.exact(name).map(|r| r.definition.clone())
        })?;
    assert!(updated.resource("two").is_none());
    runtime.lifecycle.refresh(false)?;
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
    runtime.lifecycle.refresh(false)?;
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
    runtime.apply_commands();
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
    runtime.apply_commands();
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

#[test]
fn stopping_a_script_that_is_still_running_waits_until_it_returns() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for (name, source) in [
        (
            "helper",
            "AddEventHandler('halt', function() ExecuteCommand('stop caller') end)",
        ),
        (
            "caller",
            "function halt() TriggerEvent('halt') return GetResourceState('caller') end",
        ),
    ] {
        let directory = temp.path().join(name);
        std::fs::create_dir(&directory)?;
        std::fs::write(
            directory.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        std::fs::write(directory.join("server.lua"), source)?;
    }
    let mut config = ServerConfig::default();
    config.start_resources = vec!["helper".into(), "caller".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(temp.path())?, &config)?;
    runtime.registry.admin.terminal(
        crate::config::ConsoleInput::single("add_ace resource.helper command allow")
            .context("command")?,
    );
    let state = {
        let lua = runtime.lifecycle.resources.borrow()[1].test_lua().clone();
        let _entered = crate::scripting::script_host::enter(&lua);
        lua.load("return halt()").eval::<String>()?
    };
    assert_eq!(state, "started");
    runtime.apply_commands();
    assert_eq!(runtime.names().collect::<Vec<_>>(), ["helper"]);
    Ok(())
}

#[test]
fn client_files_written_while_a_script_loads_reach_the_package() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resources = directory.path().join("resources");
    for (name, script) in [
        (
            "writer",
            "SaveResourceFile('writer', 'client.lua', 'NEW CONTENT', -1)",
        ),
        (
            "opener",
            "local file = io.open('@opener/client.lua', 'w') file:write('NEW CONTENT') file:close()",
        ),
        ("quiet", "local value = 1"),
    ] {
        let root = resources.join(name);
        std::fs::create_dir_all(&root)?;
        std::fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nclient_script 'client.lua'\nserver_script 'server.lua'\n",
        )?;
        std::fs::write(root.join("client.lua"), "OLD CONTENT")?;
        std::fs::write(root.join("server.lua"), script)?;
    }
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.local_game = true;
    config.start_resources = ["writer", "opener", "quiet"].map(str::to_owned).to_vec();
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let packages = runtime.client_packages();
    for (name, expected) in [
        ("writer", "NEW CONTENT"),
        ("opener", "NEW CONTENT"),
        ("quiet", "OLD CONTENT"),
    ] {
        let archive = packages
            .archive(name)
            .with_context(|| format!("no package for {name}"))?;
        let archive = String::from_utf8_lossy(&archive);
        assert!(archive.contains(expected), "{name}");
        assert_eq!(archive.contains("OLD CONTENT"), name == "quiet", "{name}");
    }
    Ok(())
}

#[tokio::test]
async fn an_http_handler_may_take_as_long_as_the_setting_allows() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let resource = temp.path().join("slow_http");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
    )?;
    std::fs::write(
        resource.join("server.lua"),
        "SetHttpHandler(function(request, response) kept = response end)",
    )?;
    let mut config = ServerConfig::default();
    config.start_resources.push("slow_http".into());
    let runtime = ScriptRuntime::start(&ResourceCatalog::discover(temp.path())?, &config)?;
    let (_body, input) = tokio::sync::oneshot::channel();
    let (head, mut output) = tokio::sync::oneshot::channel();
    let (chunks, _stream) = mpsc::unbounded_channel();
    runtime.registry.http.start(
        crate::server::resource_http::Request {
            resource: "slow_http".into(),
            path: "/".into(),
            address: "127.0.0.1:1".parse()?,
            method: "GET".into(),
            headers: Vec::new(),
            body: input,
            head,
            chunks,
        },
        &runtime.registry.references,
        true,
        &runtime.state,
    )?;
    let now = Instant::now();
    runtime.registry.http.poll(now + Duration::from_secs(299));
    assert!(output.try_recv().is_err());
    runtime.registry.http.poll(now + Duration::from_secs(301));
    let status = output.try_recv()?.map(|(status, _)| status.as_u16());
    assert_eq!(status, Some(504));
    Ok(())
}

#[test]
fn stream_files_of_stopped_resources_are_read_ahead() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let stream = directory.path().join("resources/clothes/stream");
    std::fs::create_dir_all(&stream)?;
    std::fs::write(
        stream.with_file_name("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\n",
    )?;
    std::fs::File::create(stream.join("hat.ydd"))?.set_len(33 * 1024 * 1024)?;
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.local_game = true;
    let catalog = ResourceCatalog::discover(&directory.path().join("resources"))?;
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    let saved = || {
        std::fs::read_dir(directory.path().join(".fxserver-stream-index-v1"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|name| name == "pack"))
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !saved() {
        ensure!(Instant::now() < deadline, "the stream files were not read");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(runtime.names().count(), 0);
    Ok(())
}

#[test]
fn resources_with_stream_files_start_one_by_one_while_the_server_keeps_running() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resources = directory.path().join("resources");
    for name in ["[clothes]/first", "[clothes]/second", "[clothes]/third"] {
        let stream = resources.join(name).join("stream");
        std::fs::create_dir_all(&stream)?;
        std::fs::write(
            resources.join(name).join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\n",
        )?;
        std::fs::write(stream.join("hat.ydd"), name)?;
    }
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.local_game = true;
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let metrics = crate::metrics::Metrics::default();
    runtime.resource_command(ResourceCommand::Ensure("[clothes]".into()), Vec::new());
    runtime.resource_command(ResourceCommand::Stop("second".into()), Vec::new());
    assert_eq!(runtime.names().count(), 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut history = vec![Vec::new()];
    while !runtime.waiting.is_empty() {
        ensure!(Instant::now() < deadline, "unfinished: {history:?}");
        runtime.tick(&metrics);
        let mut names: Vec<_> = runtime.names().collect();
        names.sort_unstable();
        if history.last() != Some(&names) {
            history.push(names);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        history,
        [
            vec![],
            vec!["first"],
            vec!["first", "second"],
            vec!["first", "second", "third"],
            vec!["first", "third"],
        ]
    );
    let packages = runtime.client_packages();
    assert!(packages.archive("third").is_some());
    Ok(())
}

#[test]
fn table_finalizers_run_once_when_a_resource_stops_or_restarts_and_at_shutdown() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let scripts = [
        (
            "watch",
            "steps = {} AddEventHandler('step', function(name) steps[#steps + 1] = name end)",
        ),
        (
            "closing",
            r#"
local function add(name, run)
    _G[name] = setmetatable({}, {__gc = function(object)
        TriggerEvent('step', name)
        if run then run(object) end
    end})
end
add('first')
add('created', function() setmetatable({}, {__gc = function() TriggerEvent('step', 'never') end}) end)
add('again', function(object) setmetatable(object, getmetatable(object)) end)
add('broken', function() error('broken') end)
add('waits', function() Wait(0) TriggerEvent('step', 'never') end)
add('own', function() TriggerEvent('closing:own') end)
add('last', function() CreateThread(function() Wait(0) TriggerEvent('step', 'never') end) end)
AddEventHandler('closing:own', function() TriggerEvent('step', 'never') end)
AddEventHandler('onResourceStop', function(name)
    if name == GetCurrentResourceName() then TriggerEvent('step', 'stop') end
end)
"#,
        ),
    ];
    for (name, script) in scripts {
        let root = directory.path().join(name);
        std::fs::create_dir(&root)?;
        std::fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        std::fs::write(root.join("server.lua"), script)?;
    }
    let mut config = ServerConfig::default();
    config.start_resources = vec!["watch".into(), "closing".into()];
    let resources = directory.path().canonicalize()?;
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)?;
    let watch = runtime.lifecycle.resources.borrow()[0].test_lua().clone();
    let globals = watch.globals();
    let take = || -> Result<Vec<String>> {
        let steps = globals.get("steps")?;
        globals.set("steps", Vec::<String>::new())?;
        Ok(steps)
    };
    let expected = [
        "stop", "last", "own", "waits", "broken", "again", "created", "first",
    ];
    let metrics = crate::metrics::Metrics::default();
    for command in [
        ResourceCommand::Restart("closing".into()),
        ResourceCommand::Stop("closing".into()),
    ] {
        runtime.resource_command(command, Vec::new());
        assert_eq!(take()?, expected);
        runtime.tick(&metrics);
        assert!(take()?.is_empty());
    }
    runtime.resource_command(ResourceCommand::Start("closing".into()), Vec::new());
    runtime.stop_all();
    assert_eq!(take()?, expected);
    Ok(())
}
