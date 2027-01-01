use std::{path::Path, process::Command};

use anyhow::{Context, Result, ensure};

use super::{RUNTIME, setup};
use crate::network::NetworkMode;

pub(super) fn dashboard(root: &Path, port: u16) -> Result<()> {
    ensure!(port != 30120, "Choose a separate txAdmin port");
    let runtime = root.join(RUNTIME);
    ensure!(
        runtime
            .join("citizen/system_resources/monitor/entrypoint.js")
            .is_file(),
        "txAdmin is missing. Start it with ./start.sh --txadmin, which downloads it"
    );
    let edited = setup::dashboard_resources(&runtime)?;
    let mode = NetworkMode::load(root)?.unwrap_or(NetworkMode::Local);
    let mut command = Command::new(root.join("node"));
    command
        .args(["-e", include_str!("monitor.cjs")])
        .current_dir(&runtime)
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("CFX_BENCH_LICENSE_KEY")
        .env_remove("TXHOST_INTERFACE")
        .env_remove("FXSERVER_PRIVATE_PANEL")
        .env_remove("FXSERVER_PANEL_EDITED")
        .env_remove("FXSERVER_MENU_EDITS")
        .env("FXSERVER_GAME_HOST", std::env::current_exe()?)
        .env("TXHOST_DATA_PATH", root.join("txData"))
        .env("TXHOST_TXA_PORT", port.to_string());
    if mode != NetworkMode::OnlineWithDashboard {
        command
            .env("TXHOST_INTERFACE", "127.0.0.1")
            .env("FXSERVER_PRIVATE_PANEL", "1");
    }
    if !edited.is_empty() {
        command.env("FXSERVER_MENU_EDITS", edited.join(", "));
    }
    crate::release_free_memory();
    let status = command.status().context("Failed to start txAdmin")?;
    ensure!(status.success(), "txAdmin exited with {status}");
    Ok(())
}
