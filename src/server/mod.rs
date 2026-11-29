mod status;

use anyhow::{Context, Result};
use tokio::{net::TcpListener, sync::oneshot};

use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

pub(super) async fn run(config: &ServerConfig) -> Result<()> {
    let catalog = ResourceCatalog::discover(&config.resources_dir)?;
    let discovered_resources: Vec<_> = catalog.names().collect();
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("could not bind HTTP listener to {}", config.bind))?;
    let scripts = ScriptRuntime::start(&catalog, &config.start_resources)?;
    let started_resources: Vec<_> = scripts.names().collect();
    let app = status::router(config, &discovered_resources, &started_resources);
    let address = listener
        .local_addr()
        .context("could not read listener address")?;
    println!(
        "FxServer-Rust HTTP status listening on http://{address} ({} resources discovered)",
        discovered_resources.len()
    );

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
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
