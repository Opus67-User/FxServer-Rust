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
