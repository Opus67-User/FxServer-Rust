#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use anyhow::Result;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn launch(artifact: &Path) -> Result<Output> {
    let directory = tempfile::tempdir()?;
    fs::create_dir(directory.path().join("resources"))?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nresources_dir = 'resources'\n",
    )?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
        .current_dir(directory.path())
        .arg("--cfx-components")
        .arg(artifact)
        .arg("server.toml")
        .env_remove("CFX_BENCH_LICENSE_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(b"quit verification\n");
    Ok(child.wait_with_output()?)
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
    assert!(diagnostics.contains("remain inactive"));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("FxServer-Rust HTTP status listening")
    );
    Ok(())
}
