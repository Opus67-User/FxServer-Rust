mod client;
mod client_resources;
mod discovery;
mod onesync;
mod script_events;
mod sessions;
mod status;
mod transport;

use std::{
    io::{self, BufRead},
    net::SocketAddr,
    thread,
};

pub(crate) use onesync::{ScriptEntity, ScriptWorld, WorldEvent};
pub(crate) use script_events::{ClientEvent, MAX_EVENT_NAME, MAX_EVENT_PAYLOAD, ServerEvent};
pub(crate) use sessions::{PlayerSnapshot, Sessions};

use anyhow::{Context, Result};
use tokio::{
    net::{TcpListener, UdpSocket},
    sync::{mpsc, oneshot},
};

use crate::{
    config::{ServerConfig, StartupState},
    resources::ResourceCatalog,
    scripting::ScriptRuntime,
};

pub(super) async fn run(config: &ServerConfig) -> Result<()> {
    let mut onesync = if config.local_onesync {
        let path = config
            .onesync_dictionary
            .as_deref()
            .context("local_onesync requires an onesync_dictionary path")?;
        Some(onesync::OneSync::new(
            path,
            config.local_onesync_population,
            config.max_clients(),
        )?)
    } else {
        None
    };
    let world = onesync.as_mut().map(|onesync| {
        let world = ScriptWorld::default();
        onesync.set_script_world(world.clone());
        world
    });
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
    let sessions = config
        .local_game
        .then(|| Sessions::new(config.max_clients()));
    let (incoming, client_events) = mpsc::channel(64);
    let (server_events, outgoing) = mpsc::channel(64);
    let game_events = sessions
        .as_ref()
        .map(|_| script_events::GameEvents { incoming, outgoing });
    let mut scripts = ScriptRuntime::start_with_state(
        &catalog,
        config,
        state.clone(),
        sessions.clone(),
        sessions.as_ref().map(|_| server_events),
        world,
    )?;
    let started_resources: Vec<_> = scripts.names().collect();
    let custom_resources = if config.local_game {
        client_resources::CustomResources::load(&catalog, &started_resources)?
    } else {
        client_resources::CustomResources::default()
    };
    let (status, discovery, mut resource_status) =
        status::router(state, &started_resources, sessions.clone());
    let app = status.merge(client::router(
        sessions.clone(),
        address,
        config.local_onesync,
        config.local_onesync_population,
        custom_resources,
    ));
    println!(
        "FxServer-Rust HTTP status listening on http://{address} ({} resources discovered)",
        catalog.names().count()
    );
    println!("FxServer-Rust UDP discovery listening on {address}");

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = shutdown_rx.await;
    });
    let mut server = std::pin::pin!(server.into_future());

    let game_server = async {
        match sessions {
            Some(sessions) => {
                transport::Transport::new(sessions)
                    .with_onesync(onesync)
                    .with_script_events(game_events)
                    .run(udp, discovery)
                    .await
            }
            None => discovery.serve(udp).await,
        }
    };
    let commands = read_resource_console()?;
    let result = tokio::select! {
        result = &mut server => result.context("HTTP server failed"),
        result = game_server => result,
        () = scripts.run(config, commands, client_events, |scripts| {
            resource_status.publish(&scripts.names().collect::<Vec<_>>());
        }) => Ok(()),
        result = tokio::signal::ctrl_c() => {
            result.context("could not listen for Ctrl+C")?;
            let _ = shutdown_tx.send(());
            server.await.context("HTTP server failed during shutdown")
        }
    };
    scripts.stop_all();
    result
}

fn read_resource_console() -> Result<mpsc::Receiver<String>> {
    let (sender, receiver) = mpsc::channel(32);
    thread::Builder::new()
        .name("resource-console".to_owned())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else {
                    break;
                };
                if sender.blocking_send(line).is_err() {
                    break;
                }
            }
        })
        .context("could not start resource console")?;
    Ok(receiver)
}
