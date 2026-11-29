mod config;
mod resources;
mod status;

use std::{env, path::PathBuf};

use anyhow::{Context, Result, ensure};
use tokio::net::TcpListener;

const USAGE: &str = "Usage: fxserver-rust [CONFIG_PATH] (default: server.toml)";

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let config_path = args.next().unwrap_or_else(|| "server.toml".into());
    ensure!(args.next().is_none(), "{USAGE}");
    if config_path == "-h" || config_path == "--help" {
        println!("{USAGE}");
        return Ok(());
    }

    let config = config::load(&PathBuf::from(config_path))?;
    let resources = resources::discover(&config.resources_dir)?;
    let resource_count = resources.len();
    let app = status::router(&config, resources)?;
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("could not bind HTTP listener to {}", config.bind))?;
    let address = listener
        .local_addr()
        .context("could not read listener address")?;
    println!(
        "FxServer-Rust HTTP status listening on http://{address} ({resource_count} resources discovered)"
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = shutdown_rx.await;
    });
    let mut server = std::pin::pin!(server.into_future());

    tokio::select! {
        result = &mut server => result.context("HTTP server failed"),
        result = tokio::signal::ctrl_c() => {
            result.context("could not listen for Ctrl+C")?;
            let _ = shutdown_tx.send(());
            server.await.context("HTTP server failed during shutdown")
        }
    }
}
