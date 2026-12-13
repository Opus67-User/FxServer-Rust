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
    let (probe, log) = crate::scripting::managed::Host::launch(&host, fs::read(&dll)?)?;
    assert_eq!(log, "managed-start\n");
    drop(probe);
    let tick = resource.join("TickProbe.net.dll");
    compile(
        r"tests\fixtures\mono_tick\TickProbe.cs",
        &tick,
        Some(&reference),
    )?;
    let (mut probe, log) = crate::scripting::managed::Host::launch(&host, fs::read(&tick)?)?;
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
    drop(probe);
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
        runtime.apply_commands(&config, false);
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
