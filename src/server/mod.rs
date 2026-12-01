mod client;
mod discovery;
mod status;

use anyhow::{Context, Result};
use tokio::{
    net::{TcpListener, UdpSocket},
    sync::oneshot,
};

use crate::{
    config::{ServerConfig, StartupState},
    resources::ResourceCatalog,
    scripting::ScriptRuntime,
};

pub(super) async fn run(config: &ServerConfig) -> Result<()> {
    let catalog =
        ResourceCatalog::discover_with_chat(&config.resources_dir, config.use_system_chat())?;
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("could not bind HTTP listener to {}", config.bind))?;
    let address = listener
        .local_addr()
        .context("could not read listener address")?;
    let udp = UdpSocket::bind(address)
        .await
        .with_context(|| format!("could not bind UDP discovery to {address}"))?;
    let state = StartupState::new(config);
    let scripts = ScriptRuntime::start_with_state(&catalog, config, state.clone())?;
    let started_resources: Vec<_> = scripts.names().collect();
    let (app, discovery) = status::router(state, &started_resources);
    println!(
        "FxServer-Rust HTTP status listening on http://{address} ({} resources discovered)",
        catalog.names().count()
    );
    println!("FxServer-Rust UDP discovery listening on {address}");

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let server = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = shutdown_rx.await;
    });
    let mut server = std::pin::pin!(server.into_future());

    tokio::select! {
        result = &mut server => result.context("HTTP server failed"),
        result = discovery.serve(udp) => result,
        result = tokio::signal::ctrl_c() => {
            result.context("could not listen for Ctrl+C")?;
            let _ = shutdown_tx.send(());
            server.await.context("HTTP server failed during shutdown")
        }
    }
}
