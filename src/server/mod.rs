mod client;
mod client_resources;
pub(crate) mod commerce;
mod discovery;
mod endpoints;
pub(crate) mod event_limits;
mod instance;
mod latent_events;
mod listing;
#[cfg(windows)]
mod mdns;
mod onesync;
pub(crate) mod registration;
pub(crate) mod resource_http;
mod script_events;
mod sessions;
mod status;
mod transport;
mod voice;

use std::{
    io::{self, BufRead},
    sync::Arc,
    thread,
    time::Duration,
};

pub(crate) use client_resources::CustomResources;
pub(crate) use onesync::{
    ClientStateBagWrite, ObjectIdCounts, OrphanMode, PlayerModifiers, PlayerProtection,
    PlayerWanted, ScriptEntity, ScriptWorld, SpawnKind, WorldEvent,
};
pub(crate) use script_events::{
    BLIP_HANDLE_BASE, BlipOperation, BlipRpc, ClientEvent, ConnectionNotice, ConnectionRequest,
    EntityCreation, EntityCreationRpc, EntityRpc, EntityRpcOperation, IncomingEvent,
    MAX_EVENT_NAME, MAX_EVENT_PAYLOAD, MAX_LATENT_EVENT_PAYLOAD, PlayerDrop, PlayerRpcOperation,
    ServerEvent,
};
pub(crate) use sessions::{PlayerSnapshot, Sessions};

use anyhow::{Context, Result};
use tokio::{
    net::{TcpListener, UdpSocket},
    sync::{mpsc, watch},
    task::JoinSet,
};

use crate::{
    config::{ServerConfig, StartupState},
    scripting::{CommandRequest, ScriptRuntime},
    watchdog::{Lane, Monitor},
};

const INCOMING_EVENT_CAPACITY: usize = 256;

struct HttpEndpoint {
    incoming: mpsc::Sender<IncomingEvent>,
    resources: mpsc::Sender<resource_http::Request>,
}

#[cfg(test)]
pub(crate) fn test_onesync_world() -> (ScriptWorld, impl FnMut()) {
    let mut onesync = onesync::OneSync::for_test(8);
    let world = onesync.create_script_world();
    (world, move || {
        onesync.process_world(0);
    })
}

pub(super) async fn run(config: ServerConfig, citizen: Option<&std::path::Path>) -> Result<()> {
    let (
        instance::ServerInstance {
            config,
            state,
            mut onesync,
            sessions,
            voice,
        },
        catalog,
    ) = instance::on_server_create(config, citizen)?;
    let config = &config;
    let monitor_mode = !config.local_game
        && config.bind.ip().is_loopback()
        && config
            .tcp_endpoints
            .iter()
            .all(|address| address.ip().is_loopback())
        && StartupState::read(&state)
            .convar(b"monitorMode")
            .is_some_and(|mode| mode != b"0");
    let onesync_settings = config.onesync_settings();
    let world = onesync
        .as_mut()
        .map(|onesync| onesync.create_script_world());
    let mut endpoints = endpoints::Bound::bind(config).await?;
    let primary_tcp = endpoints
        .tcp
        .first()
        .map(TcpListener::local_addr)
        .transpose()?;
    StartupState::write(&state).primary_tcp_port = primary_tcp.map(|address| address.port());
    let licensed = config.escrow.is_some();
    let listing = if !licensed
        || (config.online && primary_tcp.is_some_and(|address| !address.ip().is_loopback()))
    {
        listing::Listing::configured(&state, licensed)
    } else {
        None
    };
    #[cfg(windows)]
    let mdns_port = mdns::game_port(config, &StartupState::read(&state), primary_tcp);
    let (incoming, mut client_events) = mpsc::channel(INCOMING_EVENT_CAPACITY);
    let (server_events, outgoing) = mpsc::channel(INCOMING_EVENT_CAPACITY);
    let game_events = sessions.as_ref().map(|_| script_events::GameEvents {
        incoming: incoming.clone(),
        outgoing,
        state: state.clone(),
    });
    let watchdog = Arc::new(Monitor::start(config.watchdog)?);
    let mut scripts = watchdog.run(Lane::Main, || {
        ScriptRuntime::start_with_state(
            &catalog,
            config,
            state.clone(),
            sessions.clone(),
            sessions.as_ref().map(|_| server_events),
            world,
        )
    })?;
    crate::startup_profile::finish();
    let started_resources: Vec<_> = scripts.names().collect();
    let (package_sender, packages) = watch::channel(scripts.client_packages());
    let peer_blocks = endpoints::PeerBlocks::default();
    let (status, discovery, mut resource_status) = status::router(
        state.clone(),
        &started_resources
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        sessions.clone(),
        peer_blocks.clone(),
    );
    let (shutdown, _) = watch::channel::<Option<String>>(None);
    let (resource_http_tx, resource_http_rx) = mpsc::channel(64);
    let mut listeners = JoinSet::new();
    let show_banner = sessions.is_some()
        && crate::console::styled()
        && endpoints.tcp.len() == 1
        && matches!(endpoints.udp.as_slice(), [udp] if Some(udp.local_addr()?) == primary_tcp);
    if (!licensed || listing.is_some())
        && let Some((registration, address)) =
            registration::Registration::configured().zip(primary_tcp)
    {
        let registration_shutdown = shutdown.subscribe();
        let state = state.clone();
        let events = incoming.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = registration.run(address.port(), state, events) => {}
                () = wait_for_shutdown(registration_shutdown) => {}
            }
        });
    }
    if let Some(listing) = listing {
        let listing_status = resource_status.listing_snapshot();
        let listing_state = state.clone();
        let listing_shutdown = shutdown.subscribe();
        let udp = if listing.has_udp() && !endpoints.udp.is_empty() {
            let socket = endpoints.udp.remove(0).into_std()?;
            let listing_socket = UdpSocket::from_std(socket.try_clone()?)?;
            endpoints.udp.insert(0, UdpSocket::from_std(socket)?);
            Some(listing_socket)
        } else {
            None
        };
        tokio::spawn(async move {
            tokio::select! {
                () = listing.run(primary_tcp.map(|address| address.port()), udp, listing_status, listing_state) => {}
                () = wait_for_shutdown(listing_shutdown) => {}
            }
        });
    }
    if let Some(address) = primary_tcp {
        let http2 =
            crate::config::console_bool(&StartupState::read(&state).text_convar("sv_netHttp2"));
        let (tls, _) = voice::tls(http2)?;
        let app = if monitor_mode && started_resources.iter().any(|name| name == "monitor") {
            axum::Router::new().fallback(resource_http::monitor)
        } else {
            status.merge(client::router(
                sessions.clone(),
                address,
                onesync_settings,
                packages,
                state.clone(),
                config.txadmin.clone(),
            ))
        };
        for listener in endpoints.tcp {
            let address = listener.local_addr()?;
            if !show_banner {
                crate::console::info!(
                    "{}HTTP status listening on http://{address} ({} resources discovered)",
                    if crate::console::styled() {
                        ""
                    } else {
                        "FxServer-Rust "
                    },
                    catalog.names().count()
                );
            }
            let listener = peer_blocks.listener(listener, state.clone());
            let endpoint = HttpEndpoint {
                incoming: incoming.clone(),
                resources: resource_http_tx.clone(),
            };
            let app = app.clone().layer(axum::Extension(Arc::new(endpoint)));
            let graceful = shutdown.subscribe();
            let mixed = voice::MixedListener::new(
                listener,
                sessions.clone().zip(voice.clone()),
                tls.clone(),
            )
            .with_online(config.online);
            listeners.spawn(async move {
                let result = mixed.run(app, graceful).await;
                result.with_context(|| format!("HTTP server failed on {address}"))
            });
        }
    }
    if !show_banner {
        for socket in &endpoints.udp {
            crate::console::info!(
                "{}UDP discovery listening on {}",
                if crate::console::styled() {
                    ""
                } else {
                    "FxServer-Rust "
                },
                socket.local_addr()?
            );
        }
    }

    let (command_tx, commands) = read_resource_console()?;
    let discovery = discovery.with_console(command_tx.clone(), state.clone());
    let (output_tx, output_rx) = mpsc::channel(32);
    let game_shutdown = shutdown.subscribe();
    let network_watchdog = Arc::clone(&watchdog);
    let started = started_resources.len();
    let slots = config.max_clients();
    let mut game = JoinSet::new();
    if let Some(sessions) = sessions {
        game.spawn_blocking(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .context("cannot create game UDP runtime")?;
            runtime.block_on(async move {
                let sockets = endpoints
                    .udp
                    .into_iter()
                    .map(|socket| UdpSocket::from_std(socket.into_std()?))
                    .collect::<io::Result<Vec<_>>>()?;
                network_watchdog
                    .watch(Lane::Network, async move {
                        transport::Transport::new(sessions)
                            .with_onesync(onesync)
                            .with_script_events(game_events)
                            .with_convars(state)
                            .with_commands(command_tx, output_rx)
                            .run_many(sockets, discovery, game_shutdown, move || {
                                #[cfg(windows)]
                                if let Some(port) = mdns_port {
                                    mdns::announce(port);
                                }
                                if crate::startup_profile::enabled() {
                                    crate::console::info!(
                                        "Game transport ready in {:.3}s",
                                        crate::SERVER_START.elapsed().as_secs_f64()
                                    );
                                }
                                if show_banner {
                                    crate::console::game_ready(started, slots);
                                }
                            })
                            .await
                    })
                    .await
            })
        });
    } else {
        game.spawn(async move {
            network_watchdog
                .watch(
                    Lane::Network,
                    run_discovery(endpoints.udp, discovery, game_shutdown),
                )
                .await
        });
    }

    let mut resource_host_failed = false;
    let reason = tokio::select! {
        () = async {
            if let Some(service) = &config.escrow {
                service.wait_for_exit().await;
            }
        }, if config.escrow.is_some() => {
            resource_host_failed = true;
            Some("Cfx resource host exited".to_owned())
        }
        result = listeners.join_next(), if !listeners.is_empty() => {
            result.context("HTTP listener set ended")?.context("HTTP listener task failed")??;
            None
        }
        result = game.join_next() => {
            result.context("game transport task ended")?.context("game transport task failed")??;
            None
        }
        reason = watchdog.watch(Lane::Main, scripts.run(config, commands, output_tx, &mut client_events, resource_http_rx, |scripts| {
            let names = scripts.names().collect::<Vec<_>>();
            resource_status.publish(&names.iter().map(String::as_str).collect::<Vec<_>>());
            package_sender.send_replace(scripts.client_packages());
        })) => Some(reason),
        result = tokio::signal::ctrl_c() => {
            result.context("could not listen for Ctrl+C")?;
            Some("Ctrl+C".to_owned())
        }
    };
    if let Some(reason) = reason {
        crate::console::info!("-> Quitting: {reason}");
        shutdown.send_replace(Some(reason));
        let transport_result = loop {
            tokio::select! {
                result = game.join_next() => break result,
                Some(event) = client_events.recv() => {
                    if let IncomingEvent::PlayerDropped(notice) = event {
                        watchdog.run(Lane::Main, || scripts.player_dropped(notice));
                    }
                }
            }
        };
        client_events.close();
        while let Ok(event) = client_events.try_recv() {
            if let IncomingEvent::PlayerDropped(notice) = event {
                watchdog.run(Lane::Main, || scripts.player_dropped(notice));
            }
        }
        watchdog.run(Lane::Main, || scripts.stop_all());
        transport_result
            .context("game transport task ended during shutdown")?
            .context("game transport task failed during shutdown")??;
        match tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(result) = listeners.join_next().await {
                result.context("HTTP listener task failed")??;
            }
            anyhow::Ok(())
        })
        .await
        {
            Ok(result) => result?,
            Err(_) => listeners.shutdown().await,
        }
    } else {
        watchdog.run(Lane::Main, || scripts.stop_all());
    }
    if resource_host_failed {
        anyhow::bail!("Cfx resource host stopped unexpectedly");
    }
    Ok(())
}

async fn wait_for_shutdown(mut shutdown: watch::Receiver<Option<String>>) {
    let _ = shutdown.wait_for(|reason| reason.is_some()).await;
}

async fn run_discovery(
    sockets: Vec<UdpSocket>,
    discovery: discovery::Discovery,
    shutdown: watch::Receiver<Option<String>>,
) -> Result<()> {
    let sockets: Arc<[UdpSocket]> = sockets.into();
    let mut listeners = JoinSet::new();
    for endpoint in 0..sockets.len() {
        let discovery = discovery.clone();
        listeners.spawn(discovery.serve(Arc::clone(&sockets), endpoint));
    }
    tokio::select! {
        () = wait_for_shutdown(shutdown) => Ok(()),
        result = listeners.join_next(), if !listeners.is_empty() => {
            result.context("UDP discovery listener set ended")?.context("UDP discovery task failed")?
        }
    }
}

fn read_resource_console() -> Result<(mpsc::Sender<CommandRequest>, mpsc::Receiver<CommandRequest>)>
{
    let (sender, receiver) = mpsc::channel(32);
    let console = sender.clone();
    thread::Builder::new()
        .name("resource-console".to_owned())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else {
                    break;
                };
                if console
                    .blocking_send(CommandRequest::Terminal(line))
                    .is_err()
                {
                    break;
                }
            }
        })
        .context("could not start resource console")?;
    Ok((sender, receiver))
}
