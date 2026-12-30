use std::{ffi::OsString, path::Path, process::Command};

use anyhow::{Context, Result, ensure};

use super::{Launch, dashboard_options, setup};

const GAME_HOST: setup::BundledFile = setup::BundledFile {
    compressed: include_bytes!(concat!(env!("OUT_DIR"), "/escrow-host.exe.zlib")),
    size: env!("GAME_HOST_SIZE"),
    sha256: env!("GAME_HOST_SHA256"),
};
const NOTICES: setup::BundledFile = setup::BundledFile {
    compressed: include_bytes!(concat!(env!("OUT_DIR"), "/THIRD-PARTY.txt.zlib")),
    size: env!("NOTICES_SIZE"),
    sha256: env!("NOTICES_SHA256"),
};

macro_rules! bundled {
    ($root:expr, $($name:literal),+ $(,)?) => {
        $( {
            let path = $root.join($name);
            if !path.try_exists()? {
                setup::install(&path, include_bytes!(concat!(env!("FXSERVER_BUNDLE"), "/", $name)))
                    .with_context(|| format!("Cannot create {}", path.display()))?;
            }
        } )+
    }
}

fn standalone_defaults(root: &Path, mode: crate::network::NetworkMode) -> Result<()> {
    let cfg = root.join("server.cfg");
    if !cfg.try_exists()? {
        bundled!(
            root,
            "resources/[local]/freeroam/fxmanifest.lua",
            "resources/[local]/freeroam/client.lua",
        );
        let template = include_str!(concat!(env!("FXSERVER_BUNDLE"), "/server.cfg"));
        if mode == crate::network::NetworkMode::Local {
            setup::install(
                &cfg,
                template
                    .replace("0.0.0.0:30120", "127.0.0.1:30120")
                    .as_bytes(),
            )?;
        } else {
            setup::install(&cfg, template.as_bytes())?;
        }
    }
    bundled!(
        root,
        "server.toml",
        "system_resources/monitor/fxmanifest.lua",
        "system_resources/monitor/server.lua",
    );
    Ok(())
}

fn install_notices(root: &Path) -> Result<()> {
    bundled!(
        root,
        "LICENSE",
        "licenses/cfx-LICENSE",
        "licenses/cfx-COPYING.LIB"
    );
    let notices = root.join("THIRD-PARTY.txt");
    if !notices.try_exists()? {
        setup::install(&notices, &NOTICES.decode()?).context("Cannot install THIRD-PARTY.txt")?;
    }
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
    if let [flag, options @ ..] = args
        && flag == "--network-setup"
    {
        let port = super::dashboard_port(options)?.context("Expected +set txAdminPort PORT")?;
        setup::network_setup(root, port, true)?;
        return Ok(Launch::Dashboard);
    }
    let dashboard = dashboard_options(args)?;
    install_notices(root)?;
    if let Some(options) = dashboard {
        setup::dashboard(root, &GAME_HOST, options.port, options.use_cfx)?;
        return Ok(Launch::Dashboard);
    }
    let mode = setup::network_setup(root, 40120, false)?;
    standalone_defaults(root, mode)?;
    setup::base(root)?;
    crate::scripting::trust_bundled_node(root.join("node.exe"));
    if matches!(args, [flag] if flag == "--setup") {
        crate::console::info!(
            "Setup complete. Start FXServer.exe for txAdmin or FXServer.exe +exec server.cfg for standalone."
        );
        return Ok(Launch::Dashboard);
    }
    if matches!(args, [flag] if flag == "--escrow") {
        setup::escrow(root, &GAME_HOST)?;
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
    fn bundled_files_match_package_inputs() -> Result<()> {
        let package = Path::new(env!("FXSERVER_BUNDLE"));
        assert!(GAME_HOST.decode()? == std::fs::read(package.join("escrow-host.exe"))?);
        assert!(NOTICES.decode()? == std::fs::read(package.join("THIRD-PARTY.txt"))?);
        Ok(())
    }

    #[test]
    fn matching_host_skips_decode() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = dir.path().join("escrowRuntime");
        std::fs::create_dir(&runtime)?;
        setup::escrow(dir.path(), &GAME_HOST)?;
        let damaged = setup::BundledFile {
            compressed: b"invalid",
            ..GAME_HOST
        };
        setup::escrow(dir.path(), &damaged)
    }

    #[test]
    fn dashboard_notices_leave_server_data_to_txadmin() -> Result<()> {
        let temp = tempfile::tempdir()?;
        install_notices(temp.path())?;
        for name in [
            "server.cfg",
            "server.toml",
            "resources",
            "system_resources",
            "txData",
        ] {
            assert!(!temp.path().join(name).exists());
        }
        Ok(())
    }

    #[test]
    fn repeat_setup_keeps_edits_and_replaces_missing_defaults() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        standalone_defaults(root, crate::network::NetworkMode::Local)?;
        let freeroam = root.join("resources/[local]/freeroam");
        assert!(freeroam.join("fxmanifest.lua").is_file());
        assert!(freeroam.join("client.lua").is_file());
        std::fs::write(root.join("server.cfg"), "custom")?;
        std::fs::remove_file(root.join("server.toml"))?;
        std::fs::remove_dir_all(&freeroam)?;
        standalone_defaults(root, crate::network::NetworkMode::Local)?;
        assert!(!freeroam.exists());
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
