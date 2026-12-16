use super::*;
use std::fs;

#[test]
fn async_build_runs_once_per_start_even_when_always_required() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, script) in [
        (
            "builder",
            r#"
checks, builds, finishes = 0, 0, 0
RegisterResourceBuildTaskFactory('always', function()
    return {
        shouldBuild = function()
            checks = checks + 1
            return true
        end,
        build = function(name, finish)
            builds = builds + 1
            Wait(0)
            finishes = finishes + 1
            finish(true)
        end
    }
end)
"#,
        ),
        ("target", "loaded = true"),
    ] {
        let dir = root.path().join(name);
        fs::create_dir(&dir)?;
        fs::write(
            dir.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
        )?;
        fs::write(dir.join("test.lua"), script)?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let mut runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
    runtime.lifecycle.start_one("builder", 0)?;
    let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
    let metrics = crate::metrics::Metrics::default();
    for attempt in 1..=2 {
        if attempt == 1 {
            runtime.lifecycle.start_one("target", 0)?;
        } else {
            runtime.lifecycle.command_resource(
                &ResourceCommand::Restart("target".into()),
                "target",
                false,
            )?;
        }
        assert!(!runtime.names().any(|name| name == "target"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !runtime.names().any(|name| name == "target") {
            runtime.tick(&metrics);
            assert_eq!(globals.get::<i32>("checks")?, attempt);
        }
        assert!(runtime.names().any(|name| name == "target"));
        assert_eq!(globals.get::<i32>("builds")?, attempt);
        assert_eq!(globals.get::<i32>("finishes")?, attempt);
    }
    Ok(())
}
