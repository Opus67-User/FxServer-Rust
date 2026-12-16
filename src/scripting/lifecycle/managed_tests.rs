use super::*;

#[test]
fn managed_runtime_requires_explicit_trust() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for (name, script) in [
        ("explicit", "a.net.dll"),
        ("glob", "*.*"),
        ("v2", "a.net.dll"),
    ] {
        let resource = directory.path().join(name);
        std::fs::create_dir(&resource)?;
        let version = if name == "v2" { "mono_rt2 'yes'" } else { "" };
        std::fs::write(
            resource.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'\n{version}"),
        )?;
        std::fs::write(resource.join("a.net.dll"), "disabled")?;
    }
    let catalog = ResourceCatalog::discover(directory.path())?;
    let runtime = ScriptRuntime::start(&catalog, &ServerConfig::default())?;
    for name in ["explicit", "glob", "v2"] {
        let error = runtime
            .lifecycle
            .start_one(name, 0)
            .err()
            .context("unexpected start")?;
        let expected = if name == "v2" {
            "mono_rt2"
        } else {
            "managed server runtime"
        };
        assert!(error.to_string().contains(expected), "{error:#}");
        assert!(runtime.names().next().is_none());
    }
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires FX_CLASSIC_REFERENCE and .NET Framework 4 csc"]
fn managed_resource_lifecycle() -> Result<()> {
    use std::{fs, path::PathBuf, process::Command};
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("demo");
    fs::create_dir(&resource)?;
    let host_dir = tempfile::tempdir()?;
    let host = host_dir.path().join("Host.exe");
    let core = host_dir.path().join("CitizenFX.Core.Server.dll");
    let dll = resource.join("Starter.net.dll");
    let csc = PathBuf::from(std::env::var("SystemRoot")?)
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let reference = std::env::var("FX_CLASSIC_REFERENCE")?;
    let compile =
        |source: &str, output: &std::path::Path, dependency: Option<&str>| -> Result<()> {
            let mut compiler = Command::new(&csc);
            compiler
                .arg("/nologo")
                .arg(format!("/out:{}", output.display()));
            if output != host {
                compiler.arg("/target:library");
            }
            if let Some(path) = dependency {
                compiler.arg(format!("/r:{path}"));
            }
            ensure!(
                compiler.arg(source).status()?.success(),
                "could not compile {source}"
            );
            Ok(())
        };
    compile(r"tools\managed\Core.cs", &core, None)?;
    compile(r"tools\managed\Host.cs", &host, core.to_str())?;
    fs::copy(
        "tests/fixtures/mono_starter/fxmanifest.lua",
        resource.join("fxmanifest.lua"),
    )?;
    compile(
        r"tests\fixtures\mono_starter\Starter.cs",
        &dll,
        Some(&reference),
    )?;
    let config_path = directory.path().join("server.toml");
    let config_for_image = || -> Result<ServerConfig> {
        let hash = crate::scripting::managed::digest(&fs::read(&dll)?);
        fs::write(
            &config_path,
            format!(
                "start_resources = ['demo']\n[managed]\nhost = '{}'\nassemblies = {{demo = '{hash}'}}",
                host.display()
            ),
        )?;
        ServerConfig::load(&config_path)
    };
    let state = crate::config::StartupState::new(&ServerConfig::default());
    let (probe, log) = crate::scripting::managed::Host::launch(
        &host,
        fs::read(&dll)?,
        "demo",
        None,
        &state,
        Default::default(),
    )?;
    assert_eq!(log, "managed-start\n");
    drop(probe);
    let tick = resource.join("TickProbe.net.dll");
    compile(
        r"tests\fixtures\mono_tick\TickProbe.cs",
        &tick,
        Some(&reference),
    )?;
    let (mut probe, log) = crate::scripting::managed::Host::launch(
        &host,
        fs::read(&tick)?,
        "demo",
        None,
        &state,
        Default::default(),
    )?;
    assert_eq!(log, "MANAGED|start\n");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut output = String::new();
    while Instant::now() < deadline && !output.contains("MANAGED|removed") {
        if let Some(log) = probe.tick()? {
            output.push_str(&log);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(output, "MANAGED|first\nMANAGED|removed\n");
    assert!(probe.tick()?.is_none());
    assert!(probe.enqueue(&"x".repeat(65536)));
    assert!(!probe.enqueue("overflow"));
    drop(probe);
    let attributes = resource.join("Attributes.net.dll");
    compile(
        r"tests\fixtures\mono_events\Attributes.cs",
        &attributes,
        Some(&reference),
    )?;
    {
        let mut settings = crate::config::StartupState::write(&state);
        settings.set_convar(b"vmenu_label", b"alpha\0tail");
        settings.set_convar(b"vmenu_enabled", b"True");
        settings.set_convar(b"vmenu_count", b"42 items");
        settings.set_convar(b"vmenu_scale", b"2.5");
        settings.set_convar(b"vmenu_hidden", b"unavailable");
        settings.grant_convar_read("peer", b"vmenu_hidden");
        settings.set_convar(b"vmenu_binary", b"\xff");
    }
    let queries = crate::scripting::managed::Queries::default();
    assert!(
        queries
            .world
            .set_state_bag(b"global", b"count", &[42], false)
    );
    let (mut probe, mut output) = crate::scripting::managed::Host::launch(
        &host,
        fs::read(&attributes)?,
        "demo",
        None,
        &state,
        queries,
    )?;
    let published = crate::config::StartupState::read(&state).replicated_convars();
    assert_eq!(published["menu_visible"], "enabled");
    assert!(!published.contains_key("vmenu_hidden"));
    crate::config::StartupState::write(&state).set_convar(b"vmenu_hidden", b"denied");
    crate::config::StartupState::write(&state).set_convar(b"vmenu_label", b"beta");
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && probe.deadline().is_some() {
        if let Some(log) = probe.tick()? {
            output.push_str(&log);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(output, "changed\ndemo|1\ndemo|2\n");
    assert!(probe.deadline().is_none());
    drop(probe);
    fs::create_dir(resource.join("server"))?;
    fs::create_dir(resource.join("config"))?;
    fs::write(resource.join("config/sample.txt"), "sample")?;
    let dependency = resource.join("server/ProbeLibrary.dll");
    compile(
        r"tests\fixtures\mono_events\ProbeLibrary.cs",
        &dependency,
        None,
    )?;
    let events = resource.join("Events.net.dll");
    compile(
        r"tests\fixtures\mono_events\Events.cs",
        &events,
        Some(&format!("{reference},{}", dependency.display())),
    )?;
    let image = fs::read(&events)?;
    let hash = crate::scripting::managed::digest(&image);
    let library_hash = crate::scripting::managed::digest(&fs::read(&dependency)?);
    let settings = format!(
        "start_resources = ['demo']\n[managed]\nhost = '{}'\nassemblies = {{demo = '{hash}'}}\n[managed.dependencies.demo]\n'ProbeLibrary.dll' = '{library_hash}'",
        host.display()
    );
    fs::write(
        &config_path,
        settings.replace("ProbeLibrary.dll", "../ProbeLibrary.dll"),
    )?;
    assert!(ServerConfig::load(&config_path).is_err());
    fs::write(
        &config_path,
        settings.replace("ProbeLibrary.dll", "server/ProbeLibrary.dll"),
    )?;
    let trusted = ServerConfig::load(&config_path)?;
    let manifest = resource.join("fxmanifest.lua");
    let original = fs::read(&manifest)?;
    fs::copy("tests/fixtures/mono_events/fxmanifest.lua", &manifest)?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let mut active = ScriptRuntime::start(&catalog, &trusted)?;
    for input in ConsoleInput::line("managed_sample hello") {
        active.registry.admin.terminal(input);
    }
    active.apply_commands(&trusted);
    let instance = Rc::clone(&active.lifecycle.resources.borrow()[0]);
    let tick_once = || -> Result<Option<String>> {
        instance
            .managed
            .borrow_mut()
            .as_mut()
            .context("missing managed host")?
            .tick()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut output = String::new();
    while Instant::now() < deadline && !output.contains("CHECK|DONE") {
        if let Some(log) = tick_once()? {
            output.push_str(&log);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        output,
        "CHECK|cmd|0|hello|managed_sample hello\nCHECK|event|sample|42|True\nCHECK|ticks|12|1\nCHECK|DONE\n"
    );
    for command in ["restart demo", "stop demo"] {
        let current = Rc::clone(&active.lifecycle.resources.borrow()[0]);
        current.managed.borrow_mut().as_mut().unwrap().tick()?;
        for input in ConsoleInput::line(command) {
            active.registry.admin.terminal(input);
        }
        active.apply_commands(&trusted);
        assert!(current.managed.borrow().is_none());
    }
    assert_eq!(active.lifecycle.ticks.borrow().managed().count(), 0);
    let peer = directory.path().join("peer");
    fs::create_dir(&peer)?;
    fs::create_dir(peer.join("config"))?;
    fs::write(peer.join("config/sample.txt"), "sample")?;
    fs::copy(&manifest, peer.join("fxmanifest.lua"))?;
    fs::copy(&dependency, peer.join("ProbeLibrary.dll"))?;
    fs::copy(&events, peer.join("Events.net.dll"))?;
    fs::write(
        &config_path,
        format!(
            "{}\n[managed.dependencies.peer]\n'ProbeLibrary.dll' = '{library_hash}'",
            settings
                .replace("ProbeLibrary.dll", "server/ProbeLibrary.dll")
                .replace(
                    "assemblies = {demo",
                    &format!("assemblies = {{peer = '{hash}', demo")
                )
        ),
    )?;
    let pair_config = ServerConfig::load(&config_path)?;
    let pair = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &pair_config)?;
    pair.lifecycle.start_one("peer", 0)?;
    let recipients = || {
        pair.lifecycle
            .ticks
            .borrow()
            .managed()
            .map(|r| r.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(recipients(), ["demo", "peer"]);
    pair.lifecycle.stop_one("demo")?;
    pair.lifecycle.start_one("demo", 0)?;
    assert_eq!(recipients(), ["peer", "demo"]);
    drop(pair);
    fs::write(&dependency, "replaced")?;
    let error = active
        .lifecycle
        .start_one("demo", 0)
        .err()
        .context("accepted a replaced library")?;
    assert!(
        error.to_string().contains("untrusted assembly"),
        "{error:#}"
    );
    assert!(active.names().next().is_none());
    drop(active);
    fs::write(
        &manifest,
        "fx_version 'cerulean'\ngame 'gta5'\nmono_rt2 'yes'\nserver_script 'Events.net.dll'",
    )?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let skipped = ScriptRuntime::start(&catalog, &trusted)?;
    assert_eq!(skipped.names().collect::<Vec<_>>(), ["demo"]);
    assert!(
        skipped.lifecycle.resources.borrow()[0]
            .managed
            .borrow()
            .is_none()
    );
    drop(skipped);
    fs::write(manifest, original)?;
    let config = config_for_image()?;
    let catalog = ResourceCatalog::discover(directory.path())?;
    let mut runtime = ScriptRuntime::start(&catalog, &config)?;
    for command in ["restart demo", "stop demo"] {
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["demo"]);
        let old = Rc::clone(&runtime.lifecycle.resources.borrow()[0]);
        assert!(old.managed.borrow().is_some());
        for input in ConsoleInput::line(command) {
            runtime.registry.admin.terminal(input);
        }
        runtime.apply_commands(&config);
        assert!(old.managed.borrow().is_none());
    }
    assert!(runtime.names().next().is_none());
    fs::write(&dll, "replaced")?;
    let error = runtime
        .lifecycle
        .start_one("demo", 0)
        .err()
        .context("unexpected start")?;
    assert!(
        error.to_string().contains("untrusted assembly"),
        "{error:#}"
    );
    compile(r"tests\fixtures\managed_denied.cs", &dll, Some(&reference))?;
    let mut config = config_for_image()?;
    config.start_resources.clear();
    let runtime = ScriptRuntime::start(&catalog, &config)?;
    let error = runtime
        .lifecycle
        .start_one("demo", 0)
        .err()
        .context("unexpected start")?;
    assert!(error.to_string().contains("SecurityException"), "{error:#}");
    assert!(runtime.names().next().is_none());
    Ok(())
}
