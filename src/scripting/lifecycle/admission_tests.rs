use super::*;

#[test]
fn failed_constraints_start_intervening_dependency_once_across_retries() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for (name, declarations) in [
        ("watch", "server_script 'probe.lua'"),
        ("mid", ""),
        (
            "parent",
            "dependencies {'/server:38791', 'mid', '/server:38792'}",
        ),
    ] {
        let resource = root.join(name);
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\n{declarations}"),
        )?;
    }
    std::fs::write(
        root.join("watch/probe.lua"),
        r#"
        observed = {}
        for _, event in ipairs({'onResourceStarting', 'onResourceStart', 'onResourceStop'}) do
            AddEventHandler(event, function(name)
                if name == 'mid' or name == 'parent' then
                    observed[#observed + 1] = event .. ':' .. name
                end
            end)
        end
        "#,
    )?;
    let runtime =
        ScriptRuntime::start(&ResourceCatalog::discover(root)?, &ServerConfig::default())?;
    runtime.lifecycle.start_one("watch", 0)?;
    let watch = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
    let lua = watch.test_lua();
    lua.load("assert(GetResourceState('mid') == 'stopped')")
        .exec()?;
    for expected in [
        "onResourceStarting:parent,onResourceStarting:mid,onResourceStart:mid",
        "onResourceStarting:parent,onResourceStarting:mid,onResourceStart:mid,onResourceStarting:parent",
    ] {
        let error = runtime
            .lifecycle
            .start_one("parent", 0)
            .err()
            .context("unexpected parent start")?;
        assert_eq!(
            error.to_string(),
            "Resource 'parent' can't run:\n  1. server needs to be 38791 or higher\n  2. server needs to be 38792 or higher"
        );
        lua.load("assert(GetResourceState('mid') == 'started' and GetResourceState('parent') == 'stopped')").exec()?;
        assert_eq!(
            lua.load("return table.concat(observed, ',')")
                .eval::<String>()?,
            expected
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_bundled_pool_uses_authorized_schema_without_exposing_credentials() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for name in ["oxmysql", "consumer", "denied"] {
        std::fs::create_dir(root.join(name))?;
        std::fs::write(
            root.join(name).join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.js'",
        )?;
    }
    std::fs::write(
        root.join("oxmysql/main.js"),
        r#"
        function require_promise() { return {}; }
        for (const name of ['query', 'single', 'scalar', 'insert', 'update', 'prepare',
                            'rawExecute', 'transaction', 'execute', 'fetch']) {
            exports(name + '_async', (sql, values) => [{method: name, sql, id: values[0]}]);
        }
        exports('startTransaction', () => {});
        exports('awaitConnection', () => {});
        exports('isReady', () => true);
        "#,
    )?;
    let consumer = r#"
        const driver = {createPool: () => 'original'};
        function require_promise() { return driver; }
        const source = 'node_modules/mysql2/promise.js';
        const url = GetConvar('mysql_connection_string', 'unavailable');
        const options = {host:'127.0.0.1', database:'fixture', port:NaN};
        let status = 'pending';
        exports('status', () => status);
        if (GetCurrentResourceName() === 'denied') {
            if (url !== 'unavailable' || driver.createPool(options) !== 'original') throw Error('convar permission');
        } else {
            if (url !== 'mysql://127.0.0.1/fixture') throw Error('credentials exposed');
            for (const override of [{user:'user'}, {port:3307}, {database:'other'}, {host:'localhost'}]) {
                if (driver.createPool({...options, ...override}) !== 'original') throw Error('explicit connection');
            }
            const pool = driver.createPool(options);
            (async () => {
                const [[row]] = await pool.execute('SELECT ?', [42]);
                const [[second]] = await pool.query('SELECT ?', [11]);
                if (row.method !== 'rawExecute' || row.sql !== 'SELECT ?' || row.id !== 42
                    || second.method !== 'query' || second.id !== 11) throw Error('wrong rows');
                await pool.end();
                await require('assert').rejects(pool.execute('SELECT 1'), /closed/);
                status = 'verified';
            })().catch(error => status = String(error));
        }
    "#;
    for name in ["consumer", "denied"] {
        std::fs::write(root.join(name).join("main.js"), consumer)?;
    }
    let mut config = ServerConfig::default();
    config.node_executable = Some(std::env::var("NODE_EXECUTABLE")?.into());
    config.local_oxmysql = true;
    config.database_url.0 = Some("mysql://fixture:test@127.0.0.1/fixture".into());
    config.start_resources = vec!["oxmysql".into()];
    let mut runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    crate::config::StartupState::write(&runtime.state)
        .grant_convar_read("consumer", b"mysql_connection_string");
    runtime.lifecycle.start_one("denied", 0)?;
    runtime.lifecycle.start_one("consumer", 0)?;
    let probe = Rc::clone(&runtime.lifecycle.resources.borrow()[2]);
    let metrics = crate::metrics::Metrics::default();
    for _ in 0..100 {
        runtime.tick(&metrics);
        let state = probe
            .test_lua()
            .load("return exports.consumer:status()")
            .eval::<String>()?;
        if state != "pending" {
            assert_eq!(state, "verified");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("bundled query did not finish")
}

#[test]
fn plain_assetpacks_start_but_protected_files_require_entitlement() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for name in ["plain", "protected", "undeclared", "consumer"] {
        let resource = root.join(name);
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\ndependency '/assetpacks'",
        )?;
    }
    std::fs::write(root.join("protected/.fxap"), "")?;
    std::fs::write(root.join("undeclared/.fxap"), "invalid-test")?;
    std::fs::write(
        root.join("undeclared/fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'",
    )?;
    std::fs::write(root.join("undeclared/test.lua"), "imported = true")?;
    std::fs::write(root.join("consumer/local.lua"), "loaded = true")?;
    std::fs::write(
        root.join("consumer/fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'@undeclared/test.lua', 'local.lua'}",
    )?;
    let catalog = ResourceCatalog::discover(root)?;
    let runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
    runtime.lifecycle.start_one("plain", 0)?;
    for name in ["protected", "undeclared"] {
        let error = runtime
            .lifecycle
            .start_one(name, 0)
            .err()
            .context("unexpected protected start")?;
        assert!(format!("{error:#}").contains("entitlement"), "{error:#}");
        let (_, entry) = runtime.lifecycle.registry.find(name).unwrap();
        assert!(entry.status.state.get() == ResourceState::Stopped);
    }
    runtime.lifecycle.start_one("consumer", 0)?;
    let resources = runtime.lifecycle.resources.borrow();
    let consumer = resources
        .iter()
        .find(|r| r.name.as_ref() == "consumer")
        .unwrap();
    consumer
        .test_lua()
        .load(
            r#"
                assert(loaded and not imported)
                assert(LoadResourceFile("undeclared", ".fxap") == nil)
                assert(LoadResourceFile("undeclared", "test.lua") == nil)
                assert(not io.open("@undeclared/test.lua", "r"))
                assert(not SaveResourceFile("consumer", ".FXAP", "blocked", -1))
            "#,
        )
        .exec()?;
    Ok(())
}

#[test]
fn local_oxmysql_honors_an_explicit_pin_and_rejects_external_scripts() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("oxmysql");
    std::fs::create_dir(&resource)?;
    let source = b"throw Error('must never execute')";
    std::fs::write(resource.join("build.js"), source)?;
    let other = root.join("other");
    std::fs::create_dir(&other)?;
    std::fs::write(
        other.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'",
    )?;
    std::fs::write(other.join("build.js"), source)?;
    for (script, pin, reason) in [
        (
            "build.js",
            "[node_module_sha256]\noxmysql = '0000000000000000000000000000000000000000000000000000000000000000'",
            "SHA-256 mismatch",
        ),
        ("@other/build.js", "", "its own resource"),
    ] {
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
        )?;
        let catalog = ResourceCatalog::discover(root)?;
        let path = root.join("server.toml");
        std::fs::write(
            &path,
            format!(
                "node_executable = '{}'\nlocal_oxmysql = true\n{pin}",
                resource.join("build.js").display()
            ),
        )?;
        let config = ServerConfig::load(&path)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let error = runtime
            .lifecycle
            .start_one("oxmysql", 0)
            .err()
            .context("unexpected database host")?;
        assert!(format!("{error:#}").contains(reason), "{error:#}");
        assert!(runtime.names().next().is_none());
    }
    Ok(())
}

#[test]
fn embedded_database_uses_owner_permissions_and_rejects_duplicate_drivers() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("customdb");
    std::fs::create_dir_all(resource.join("packages"))?;
    let source = r#"
        function require_promise() { return {createPool() {}}; }
        GetConvar('mysql_connection_string', '');
        for (const name of ['isReady', 'startTransaction', 'awaitConnection']) exports(name, () => true);
    "#;
    std::fs::write(resource.join("packages/adapter.js"), source)?;
    let mut config = ServerConfig::default();
    config.node_executable = Some(resource.join("packages/adapter.js"));
    config.local_oxmysql = true;
    for (scripts, expected) in [
        (
            "'packages/adapter.js'",
            "customdb cannot read mysql_connection_string",
        ),
        (
            "'packages/adapter.js','packages/adapter.js'",
            "multiple OxMySQL bundles",
        ),
    ] {
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {{{scripts}}}"),
        )?;
        let runtime = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
        crate::config::StartupState::write(&runtime.state)
            .grant_convar_read("another", b"mysql_connection_string");
        let error = runtime
            .lifecycle
            .start_one("customdb", 0)
            .err()
            .context("unexpected driver start")?;
        assert!(format!("{error:#}").contains(expected), "{error:#}");
        assert!(runtime.names().next().is_none());
    }
    Ok(())
}

#[test]
fn ox_core_refuses_unreviewed_server_code_before_starting_node() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("ox_core");
    std::fs::create_dir(&resource)?;
    std::fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.js'",
    )?;
    std::fs::write(
        resource.join("server.js"),
        "throw Error('must never execute')",
    )?;
    let catalog = ResourceCatalog::discover(root)?;
    let mut config = ServerConfig::default();
    config.local_game = true;
    config.node_executable = Some(resource.join("server.js"));
    config.local_oxmysql = true;
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    let error = runtime
        .lifecycle
        .start_one("ox_core", 0)
        .err()
        .context("unexpected Ox Core start")?;
    assert!(format!("{error:#}").contains("SHA-256 mismatch"));
    assert!(runtime.names().next().is_none());
    Ok(())
}

#[test]
fn unavailable_server_runtimes_fail_closed_for_local_resources() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for (name, script) in [
        ("explicit", "a.js"),
        ("glob", "*.*"),
        ("csharp", "server.net.dll"),
    ] {
        let resource = directory.path().join(name);
        std::fs::create_dir(&resource)?;
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'"),
        )?;
        std::fs::write(resource.join("a.js"), "throw Error('disabled')")?;
        if name == "csharp" {
            std::fs::write(resource.join(script), b"disabled runtime fixture")?;
        }
    }
    let catalog = ResourceCatalog::discover(directory.path())?;
    let runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
    for name in ["explicit", "glob", "csharp"] {
        let error = runtime
            .lifecycle
            .start_one(name, 0)
            .err()
            .context("unexpected start")?;
        let expected = if name == "csharp" {
            super::super::CSHARP_PERMISSION
        } else {
            "server runtime"
        };
        assert!(error.to_string().contains(expected), "{error:#}");
        assert!(runtime.names().next().is_none());
    }
    Ok(())
}
