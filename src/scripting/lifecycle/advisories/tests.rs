use super::super::ScriptRuntime;
use crate::{
    config::{ConsoleInput, ServerConfig},
    resources::ResourceCatalog,
};

const LIST: &str = r#"{"advisories":[
    {"resource_name":"radar","affected_versions":"<1.3.2","severity":"critical","summary":"XSS","created_at":"2020-01-01T00:00:00Z"},
    {"resource_name":"library","affected_versions":"<3.0.0","severity":"medium","summary":"Crash","created_at":"2020-01-01T00:00:00Z"}
]}"#;

fn runtime(root: &std::path::Path, radar_version: &str) -> anyhow::Result<ScriptRuntime> {
    let resources = root.join("resources");
    for (name, version) in [("radar", radar_version), ("library", "2.0.0")] {
        std::fs::create_dir_all(resources.join(name))?;
        std::fs::write(
            resources.join(name).join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nversion '{version}'\n"),
        )?;
    }
    let mut config = ServerConfig::default();
    config.server_root = root.to_path_buf();
    config.start_resources = vec!["library".to_owned(), "radar".to_owned()];
    ScriptRuntime::start(&ResourceCatalog::discover(&resources)?, &config)
}

fn started(runtime: &ScriptRuntime) -> Vec<String> {
    let mut names: Vec<_> = runtime.names().collect();
    names.sort();
    names
}

fn command(runtime: &ScriptRuntime, line: &str) -> String {
    let admin = &runtime.registry.admin;
    admin.capture_console(|| admin.terminal(ConsoleInput::single(line).unwrap()))
}

#[test]
fn cached_advisories_block_vulnerable_resources_and_warn_about_the_rest() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    std::fs::create_dir_all(root.join("cache"))?;
    std::fs::write(root.join("cache/resource_advisories.json"), LIST)?;

    let runtime = runtime(root, "1.3.1")?;
    assert_eq!(started(&runtime), ["library"]);
    let status = command(&runtime, "resource_advisories");
    for expected in [
        "2 resource advisories loaded (from cache).\n",
        "^1Resource ^3library^1 (version 2.0.0) is affected by a known security vulnerability:^7\n",
        "  ^3[MEDIUM]^7 Crash\n",
        "^1Resources that are blocked from starting:^7\n  ^3radar^7 (1.3.1): ^1[CRITICAL]^7 XSS (affected versions: <1.3.2)\n",
    ] {
        assert!(status.contains(expected), "{status}");
    }
    assert!(
        command(&runtime, "resource_advisories list").contains(
            "  ^1[CRITICAL]^7 radar (<1.3.2) [blocking since 2020-01-08 00:00 UTC]: XSS\n"
        )
    );
    assert_eq!(
        command(&runtime, "resource_advisories other"),
        "Usage: resource_advisories [status|list|refresh]\n"
    );
    Ok(())
}

#[test]
fn a_new_list_stops_running_resources_and_updated_ones_keep_running() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    for (version, expected) in [
        ("1.3.1", vec!["library"]),
        ("1.3.2", vec!["library", "radar"]),
    ] {
        let runtime = runtime(directory.path(), version)?;
        assert_eq!(started(&runtime), ["library", "radar"]);
        let now = std::time::Instant::now();
        let checker = &runtime.lifecycle.advisories;
        checker.accept(LIST, now).unwrap();
        runtime.lifecycle.stop_blocked_resources();
        assert_eq!(started(&runtime), expected);
        assert_eq!(runtime.lifecycle.check_running_resources(true), 1);
        assert_eq!(runtime.lifecycle.check_running_resources(true), 0);

        assert!(checker.accept("<html>", now).is_err());
        checker.fail("offline", now);
        assert_eq!(started(&runtime), expected);
        assert!(
            command(&runtime, "resource_advisories")
                .contains("The last update attempt failed: offline\n")
        );
    }
    Ok(())
}

#[test]
fn a_downloaded_list_is_saved_without_an_existing_cache_folder() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let runtime = runtime(root, "1.3.2")?;
    for _ in 0..2 {
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Ok(LIST.to_owned()))?;
        let checker = &runtime.lifecycle.advisories;
        checker.request.replace(Some((receiver, false)));
        runtime.lifecycle.tick_advisories(std::time::Instant::now());
        let saved = std::fs::read_to_string(root.join("cache/resource_advisories.json"))?;
        assert_eq!(saved, LIST);
        std::fs::remove_dir_all(root.join("cache"))?;
    }
    Ok(())
}
