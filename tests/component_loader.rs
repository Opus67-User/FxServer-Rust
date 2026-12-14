#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use anyhow::{Result, ensure};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn launch(artifact: &Path) -> Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fxserver-rust"));
    command.arg("--cfx-components").arg(artifact);
    run(command, false)
}

fn run(mut command: Command, initialize: bool) -> Result<Output> {
    let directory = tempfile::tempdir()?;
    fs::create_dir(directory.path().join("resources"))?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nresources_dir = 'resources'\n",
    )?;
    command.arg("server.toml");
    if initialize {
        fs::write(
            directory.path().join("server.cfg"),
            "ensure system_fixture\nensure system_fixture\nensure protected_fixture\n",
        )?;
        command.args(["+exec", "server.cfg"]);
    }
    let mut child = command
        .current_dir(directory.path())
        .env_remove("CFX_BENCH_LICENSE_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(b"refresh\nensure system_fixture\nquit verification\n");
    let result = child.wait_with_output()?;
    if result.status.success() {
        assert_eq!(directory.path().join("cache/files").is_dir(), initialize);
    }
    Ok(result)
}

fn initialize(directory: &Path) -> Result<Output> {
    let executable = directory.join("fxserver-rust.exe");
    fs::copy(env!("CARGO_BIN_EXE_fxserver-rust"), &executable)?;
    let mut command = Command::new(executable);
    command.arg("--cfx-init");
    run(command, true)
}

fn copy_runtime(source: &Path, destination: &Path) -> Result<()> {
    let kind = source.symlink_metadata()?.file_type();
    if kind.is_file() {
        fs::copy(source, destination)?;
    } else {
        ensure!(kind.is_dir(), "unexpected Mono entry");
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_runtime(&entry.path(), &destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

#[test]
fn escrow_refuses_unsafe_or_incomplete_startup_before_listening() -> Result<()> {
    let root = tempfile::tempdir()?;
    let executable = root.path().join("fxserver-rust.exe");
    fs::copy(env!("CARGO_BIN_EXE_fxserver-rust"), &executable)?;
    fs::create_dir(root.path().join("resources"))?;
    for (cfg, expected) in [
        ("", "expected a private sv_licenseKey"),
        ("endpoint_add_tcp 0.0.0.0:0", "loopback"),
        ("endpoint_add_udp 0.0.0.0:0", "loopback"),
        (
            "sv_licenseKey private_test_value",
            "Cfx resource host stopped before authentication. No key was sent.",
        ),
    ] {
        fs::write(root.path().join("server.cfg"), cfg)?;
        let output = Command::new(&executable)
            .current_dir(root.path())
            .env_remove("CFX_BENCH_LICENSE_KEY")
            .args(["--cfx-escrow", "+exec", "server.cfg"])
            .output()?;
        let console = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success());
        assert!(!console.contains("private_test_value"));
        let expected = if cfg!(cfx_escrow_bridge) {
            expected
        } else {
            "requires a Windows x64 build with the optional Cfx bridge"
        };
        assert!(console.contains(expected), "{console}");
    }
    Ok(())
}

#[test]
fn component_modes_never_start_portable_setup_or_the_dashboard_host() -> Result<()> {
    let root = tempfile::tempdir()?;
    let executable = root.path().join("FXServer.exe");
    fs::copy(env!("CARGO_BIN_EXE_fxserver-rust"), &executable)?;
    fs::write(
        root.path().join("portable-setup.exe"),
        b"invalid executable",
    )?;
    fs::write(
        root.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nresources_dir = 'resources'\n",
    )?;
    for mode in ["--cfx-components", "--cfx-init"] {
        for args in [
            vec![],
            vec!["+set", "txAdminPort", "40120"],
            vec!["server.toml"],
        ] {
            let mut command = Command::new(&executable);
            command.current_dir(root.path()).arg(mode);
            if mode == "--cfx-components" {
                command.arg(root.path());
            }
            let output = command
                .args(args)
                .env_remove("CFX_BENCH_LICENSE_KEY")
                .output()?;
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success());
            assert!(error.contains("99 DLLs"), "{mode}: {error}");
            assert!(!root.path().join("txRuntime").exists());
        }
    }
    Ok(())
}

#[test]
fn rejects_partial_and_forged_component_sets_before_listening() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("components.json"), r#"["svadhesive"]"#)?;
    fs::write(root.path().join("svadhesive.dll"), b"fixture")?;
    let partial = launch(root.path())?;
    assert!(!partial.status.success());
    assert!(String::from_utf8_lossy(&partial.stderr).contains("99 DLLs"));
    for id in 0..98 {
        fs::write(root.path().join(format!("{id}.dll")), b"fixture")?;
    }
    let forged = launch(root.path())?;
    assert!(!forged.status.success());
    assert!(String::from_utf8_lossy(&forged.stderr).contains("no DLLs loaded"));
    assert!(!String::from_utf8_lossy(&forged.stdout).contains("listening"));
    let init = initialize(root.path())?;
    assert!(!init.status.success());
    assert!(String::from_utf8_lossy(&init.stderr).contains("no DLLs loaded"));
    Ok(())
}

#[test]
#[ignore = "requires CFX_COMPONENT_DIR pointing to an original Windows 38781 or 38790 directory"]
fn initializes_native_graph_before_rust_startup() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let artifact = std::env::var_os("CFX_COMPONENT_DIR").unwrap();
    for entry in fs::read_dir(&artifact)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.eq_ignore_ascii_case("components.json")
            || entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
        {
            fs::copy(entry.path(), folder.path().join(name))?;
        }
    }
    let missing = initialize(folder.path())?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("citizen/clr2"));
    copy_runtime(
        &Path::new(&artifact).join("citizen/clr2"),
        &folder.path().join("citizen/clr2"),
    )?;
    let system = folder.path().join("citizen/system_resources");
    for name in ["system_fixture", "protected_fixture"] {
        let resource = system.join(name);
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\ndependency '/assetpacks'\nserver_script 'test.lua'",
        )?;
        fs::write(
            resource.join("test.lua"),
            "assert(GetConvar('citizen_dir', '') ~= '')\nprint('INIT_STARTED_' .. GetCurrentResourceName())",
        )?;
    }
    fs::write(system.join("protected_fixture/.fxap"), "invalid-test")?;
    let output = initialize(folder.path())?;
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{:?}: {diagnostics} {}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(diagnostics.contains("verified 29 component manifests"));
    assert!(
        diagnostics.contains("Native citizen:server:main instances: 0."),
        "{diagnostics}"
    );
    assert!(
        diagnostics
            .contains("Initialized 27 native components including svadhesive through CoreRT"),
        "{diagnostics}"
    );
    assert!(diagnostics.contains("remain inactive"));
    let registration = if diagnostics.contains("Windows 38781:") {
        44
    } else {
        45
    };
    assert!(
        diagnostics.contains(&format!(
            "Subscribed to native OnServerCreate (registration {registration})."
        )),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("Disconnected from native OnServerCreate (0 notifications)."),
        "{diagnostics}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.matches("INIT_STARTED_system_fixture").count(),
        2,
        "{stdout} {diagnostics}"
    );
    assert!(!stdout.contains("INIT_STARTED_protected_fixture"));
    assert!(
        diagnostics.contains("requires Cfx entitlement"),
        "{diagnostics}"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("FxServer-Rust HTTP status listening")
    );
    Ok(())
}

#[test]
#[ignore = "requires CFX_COMPONENT_DIR pointing to an original Windows 38781 or 38790 directory"]
fn starts_rust_after_constructing_native_components() -> Result<()> {
    let output = launch(
        Path::new(&std::env::var_os("CFX_COMPONENT_DIR").unwrap())
            .canonicalize()?
            .as_path(),
    )?;
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{diagnostics}");
    assert!(diagnostics.contains("verified 29 component manifests"));
    assert!(diagnostics.contains("Created 18 native components including svadhesive"));
    assert!(!diagnostics.contains("native OnServerCreate"));
    assert!(diagnostics.contains("remain inactive"));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("FxServer-Rust HTTP status listening")
    );
    Ok(())
}

#[test]
#[cfg(not(fxserver_bundle))]
fn dashboard_reads_private_profile_license_before_game_start() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let package = dir.path();
    let data = package.join("external profile");
    let runtime = package.join("txRuntime");
    fs::create_dir_all(data.join("resources"))?;
    fs::create_dir(&runtime)?;
    fs::write(package.join("portable-setup.exe"), b"")?;
    fs::write(package.join("node.exe"), b"")?;
    fs::write(package.join("server.cfg"), "sv_licenseKey wrong_profile")?;
    fs::write(data.join("selected.cfg"), "exec private.cfg")?;
    let executable = runtime.join("FXServer.exe");
    fs::copy(env!("CARGO_BIN_EXE_fxserver-rust"), &executable)?;
    for (private, trusted, expected) in [
        ("", true, "Trusted Escrow Lua requires sv_licenseKey"),
        (
            "sv_licenseKey test_value",
            false,
            "Cfx resource host stopped before authentication",
        ),
        (
            "set sv_licenseKey \"invalid test_value\"",
            false,
            "expected a private sv_licenseKey",
        ),
    ] {
        fs::write(data.join("private.cfg"), private)?;
        let extra = if trusted {
            "escrow_lua_resources = ['sample']"
        } else {
            ""
        };
        fs::write(
            data.join("server.toml"),
            format!("bind = '127.0.0.1:0'\nlocal_game = true\n{extra}\n"),
        )?;
        let output = Command::new(&executable)
            .current_dir(&data)
            .env_remove("CFX_BENCH_LICENSE_KEY")
            .args(["+set", "txAdminServerMode", "true", "+exec", "selected.cfg"])
            .output()?;
        let console = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success());
        assert!(!console.contains("test_value") && !console.contains("wrong_profile"));
        assert!(console.contains(expected), "{console}");
    }
    Ok(())
}
