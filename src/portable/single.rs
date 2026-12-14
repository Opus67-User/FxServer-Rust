use std::{ffi::OsString, path::Path, process::Command};

use anyhow::{Context, Result, ensure};

use super::{Launch, dashboard_port, setup};

const GAME_HOST: &[u8] = include_bytes!(concat!(env!("FXSERVER_BUNDLE"), "/escrow-host.exe"));

fn defaults(root: &Path) -> Result<()> {
    macro_rules! bundled {
        ($($name:literal),+ $(,)?) => {
            $( {
                let path = root.join($name);
                if !path.try_exists()? {
                    setup::install(&path, include_bytes!(concat!(env!("FXSERVER_BUNDLE"), "/", $name)))
                        .with_context(|| format!("Cannot create {}", path.display()))?;
                }
            } )+
        }
    }
    bundled!(
        "server.cfg",
        "server.toml",
        "LICENSE",
        "licenses/cfx-LICENSE",
        "licenses/cfx-COPYING.LIB",
        "THIRD-PARTY.txt",
        "resources/[local]/example/fxmanifest.lua",
        "resources/[local]/example/server.lua",
        "system_resources/monitor/fxmanifest.lua",
        "system_resources/monitor/server.lua",
    );
    Ok(())
}

pub(super) fn launch(exe: &Path, args: &[OsString], child: bool) -> Result<Launch> {
    let root = exe.parent().context("Missing server directory")?;
    if child && root.ends_with("txRuntime") {
        return Ok(Launch::Game(Some(
            root.parent()
                .context("Missing dashboard directory")?
                .to_owned(),
        )));
    }
    if matches!(args, [flag] if flag == "--install-wmic") {
        setup::prepare_wmic()?;
        return Ok(Launch::Dashboard);
    }
    let port = dashboard_port(args)?;
    crate::console::info!("FxServer-Rust | {}", root.display());
    defaults(root)?;
    setup::base(root)?;
    if let Some(port) = port {
        setup::dashboard(root, GAME_HOST, port, false)?;
        return Ok(Launch::Dashboard);
    }
    if matches!(args, [flag] if flag == "--setup") {
        crate::console::info!(
            "Setup complete. Start FXServer.exe for txAdmin or FXServer.exe +exec server.cfg for standalone."
        );
        return Ok(Launch::Dashboard);
    }
    if matches!(args, [flag] if flag == "--escrow") {
        setup::escrow(root, GAME_HOST)?;
        let status = Command::new(root.join("escrowRuntime/fxserver-rust.exe"))
            .current_dir(root)
            .args(["--cfx-escrow", "server.toml", "+exec", "server.cfg"])
            .status()?;
        ensure!(status.success(), "Escrow host exited with {status}");
        return Ok(Launch::Dashboard);
    }
    Ok(Launch::Game(Some(root.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_setup_keeps_edits_and_replaces_missing_defaults() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        defaults(root)?;
        std::fs::write(root.join("server.cfg"), "custom")?;
        std::fs::remove_file(root.join("server.toml"))?;
        defaults(root)?;
        assert_eq!(std::fs::read(root.join("server.cfg"))?, b"custom");
        assert!(root.join("server.toml").is_file());
        assert!(!root.join("portable-setup.exe").exists());
        Ok(())
    }

    #[test]
    fn dashboard_child_skips_setup() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("txRuntime/FXServer.exe");
        let Launch::Game(Some(root)) = launch(&exe, &[], true)? else {
            anyhow::bail!("Expected dashboard child")
        };
        assert_eq!(root, dir.path());
        assert!(!root.join("server.cfg").exists());
        Ok(())
    }
}
