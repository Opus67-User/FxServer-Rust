#[path = "../network.rs"]
mod network;
#[path = "../portable/transfer.rs"]
mod transfer;

mod console {
    pub(crate) use std::println as info;

    pub(crate) fn live() -> bool {
        false
    }

    pub(crate) fn colors_enabled() -> bool {
        false
    }

    pub(crate) fn terminal_width() -> usize {
        80
    }
}

#[path = "../portable/setup.rs"]
mod setup;

fn release_free_memory() {}

use anyhow::{Context, Result, ensure};
use setup::{base, dashboard, dashboard_resources, escrow, prepare_wmic};
use std::env;

fn main() -> Result<()> {
    let mode = env::args_os().nth(1);
    if mode.as_deref() == Some("wmic".as_ref()) {
        return prepare_wmic();
    }
    let root = env::current_dir()?;
    ensure!(
        root.join("fxserver-rust.exe").is_file(),
        "Run from the extracted release directory"
    );
    if mode.as_deref() == Some("network-setup".as_ref()) {
        setup::network_setup(&root, 40120, true)?;
        return Ok(());
    }
    if mode.as_deref() == Some("dashboard-resources".as_ref()) {
        let edited = dashboard_resources(&root.join("txRuntime"))?;
        if !edited.is_empty() {
            println!("Monitor resource was edited: {}", edited.join(", "));
        }
        return Ok(());
    }
    if mode.as_deref() == Some("txadmin".as_ref()) {
        let port = env::args()
            .nth(2)
            .map(|value| value.parse::<u16>())
            .transpose()
            .context("Invalid txAdmin port")?
            .unwrap_or(40120);
        return dashboard(
            &root,
            std::fs::read(root.join("fxserver-rust.exe"))?,
            port,
            env::args_os()
                .nth(3)
                .is_some_and(|arg| arg == "--txadmin-cfx"),
        )
        .context("Failed to run txAdmin");
    }
    base(&root)?;
    if mode.as_deref() == Some("escrow".as_ref()) {
        return escrow(&root, std::fs::read(root.join("fxserver-rust.exe"))?)
            .context("Failed to prepare Asset Escrow");
    }
    Ok(())
}
