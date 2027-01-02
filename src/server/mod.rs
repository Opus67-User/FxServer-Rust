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
mod portal;
pub(crate) mod registration;
pub(crate) mod resource_http;
mod script_events;
mod sessions;
mod status;
mod transport;
mod voice;
mod website_ping;

use std::{
    io::{self, BufRead},
    sync::Arc,
    thread,
    time::Duration,
};

pub(crate) use listing::PUBLIC_LIST;

pub(crate) const NAME: &str = "FXServer-master SERVER v1.0.0.38435 win32";
const USER_AGENT: &str = concat!("FxServer-Rust/", env!("CARGO_PKG_VERSION"));

pub(crate) use client_resources::{ChangedStreams, CustomResources, Prepared};
pub(crate) use onesync::{
    ClientStateBagWrite, DECOY_NEEDS_ONESYNC, DecoyAction, DecoyAnim, DecoyBehavior, DecoyChange,
    DecoyPose, DecoyResult, DecoyShot, DecoyWeapon, ObjectIdCounts, OrphanMode, PlayerModifiers,
    PlayerProtection, PlayerWanted, ScriptEntity, ScriptWorld, SpawnKind, WorldEvent, in_world,
    pack_fog_of_war,
};
pub(crate) use script_events::{
    BLIP_HANDLE_BASE, BlipOperation, BlipRpc, ClientEvent, ConnectionNotice, ConnectionRequest,
    EntityCreation, EntityCreationRpc, EntityRpc, EntityRpcOperation, IncomingEvent,
    MAX_EVENT_NAME, MAX_EVENT_PAYLOAD, MAX_SENT_EVENT_PAYLOAD, PlayerDrop, PlayerRpcOperation,
    ResourceChange, ServerEvent,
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

pub(crate) const QUEUE_CAPACITY: usize = 65_536;

struct HttpEndpoint {
    incoming: mpsc::Sender<IncomingEvent>,
    resources: mpsc::Sender<resource_http::Request>,
    body_ready: Arc<tokio::sync::Notify>,
    state: crate::config::SharedStartupState,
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
    let escrow = config.escrow.clone();
    let result = serve(config, citizen).await;
    if let Some(service) = escrow {
        service.close();
    }
    result
}

async fn serve(config: ServerConfig, citizen: Option<&std::path::Path>) -> Result<()> {
    crate::scripting::check_node_ahead(&config);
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
    if let Some(address) = primary_tcp {
        let mut state = StartupState::write(&state);
        state.primary_tcp_port = Some(address.port());
        state.set_convar(b"netPort", address.port().to_string().as_bytes());
    }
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
    let (incoming, mut client_events) = mpsc::channel(QUEUE_CAPACITY);
    let (server_events, outgoing) = mpsc::channel(QUEUE_CAPACITY);
    let (change_sender, resource_changes) = mpsc::unbounded_channel();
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
    let map_sources = onesync.as_mut().and_then(onesync::OneSync::watch_maps);
    if let Some(maps) = &map_sources {
        let _ = maps.send(scripts.resource_roots());
    }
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
    let (resource_http_tx, resource_http_rx) = mpsc::channel(256);
    let body_ready = scripts.http_body_ready();
    let mut listeners = JoinSet::new();
    let mut background = JoinSet::new();
    let show_banner = sessions.is_some()
        && crate::console::styled()
        && endpoints.tcp.len() == 1
        && matches!(endpoints.udp.as_slice(), [udp] if Some(udp.local_addr()?) == primary_tcp);
    if let Some((registration, address)) =
        registration::Registration::configured(&state, listing.is_some()).zip(primary_tcp)
    {
        let registration_shutdown = shutdown.subscribe();
        let state = state.clone();
        let events = incoming.clone();
        background.spawn(async move {
            tokio::select! {
                () = registration.run(address.port(), state, events) => {}
                () = wait_for_shutdown(registration_shutdown) => {}
            }
        });
    }
    if StartupState::read(&state).convar(b"sv_pure_verify_client_settings") == Some(b"true") {
        crate::console::error!(
            "sv_pure_verify_client_settings has no effect: this server cannot check the settings of clients. sv_pureLevel still works."
        );
    }
    if licensed && listing.is_none() {
        if listing::requested(&StartupState::read(&state)) {
            crate::console::error!(
                "The public server list needs Online mode and a public address. Run FXServer.exe --network-setup to change it."
            );
        } else if config.online {
            crate::console::info!(
                "sv_master1 is empty, so this server does not ask for a public entry. Remove that line from server.cfg to change it."
            );
        }
        let portal_state = state.clone();
        let portal_shutdown = shutdown.subscribe();
        background.spawn(async move {
            tokio::select! {
                () = async {
                    let limited = portal::load(&portal_state, true).await;
                    portal::retry(&portal_state, limited, std::future::pending).await;
                } => {}
                () = wait_for_shutdown(portal_shutdown) => {}
            }
        });
    }
    if let Some(listing) = listing {
        let ping_state = state.clone();
        let ping_shutdown = shutdown.subscribe();
        background.spawn(async move {
            tokio::select! {
                () = website_ping::run(ping_state) => {}
                () = wait_for_shutdown(ping_shutdown) => {}
            }
        });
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
        let listed = async move {
            let mut limited = false;
            if licensed {
                limited = portal::load(&listing_state, true).await;
                tokio::spawn(portal::report_listing(listing_state.clone()));
            }
            let port = primary_tcp.map(|address| address.port());
            let heartbeats = async || {
                listing
                    .run(port, udp.as_ref(), &listing_status, &listing_state)
                    .await
            };
            portal::retry(&listing_state, limited, heartbeats).await;
            heartbeats().await;
        };
        background.spawn(async move {
            tokio::select! {
                () = listed => {}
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
                body_ready: Arc::clone(&body_ready),
                state: state.clone(),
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

    let (command_tx, commands) = read_resource_console(&state)?;
    let discovery = discovery.with_console(command_tx.clone(), state.clone());
    let (output_tx, output_rx) = mpsc::channel(QUEUE_CAPACITY);
    let game_shutdown = shutdown.subscribe();
    let network_watchdog = Arc::clone(&watchdog);
    let started = started_resources.len();
    crate::scripting::txadmin::warn_about_edits(&state);
    crate::portable::update::notify(&state);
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
                            .with_resource_changes(resource_changes)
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
                                    crate::console::game_ready(started);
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

    crate::release_free_memory();
    ServerTasks {
        shutdown,
        listeners,
        game,
        background,
    }
    .supervise(
        config,
        &watchdog,
        &mut scripts,
        &mut client_events,
        async |scripts, client_events| {
            scripts
                .run(
                    commands,
                    output_tx,
                    client_events,
                    resource_http_rx,
                    |scripts| {
                        let names = scripts.names().collect::<Vec<_>>();
                        resource_status
                            .publish(&names.iter().map(String::as_str).collect::<Vec<_>>());
                        let replaced = package_sender.send_replace(scripts.client_packages());
                        tokio::task::spawn_blocking(move || drop(replaced));
                        for change in scripts.take_client_changes() {
                            let _ = change_sender.send(change);
                        }
                        if let Some(maps) = &map_sources {
                            let _ = maps.send(scripts.resource_roots());
                        }
                    },
                )
                .await
        },
    )
    .await
}

struct ServerTasks {
    shutdown: watch::Sender<Option<String>>,
    listeners: JoinSet<Result<()>>,
    game: JoinSet<Result<()>>,
    background: JoinSet<()>,
}

impl ServerTasks {
    async fn supervise(
        self,
        config: &ServerConfig,
        watchdog: &Monitor,
        scripts: &mut ScriptRuntime,
        client_events: &mut mpsc::Receiver<IncomingEvent>,
        run_scripts: impl AsyncFnOnce(&mut ScriptRuntime, &mut mpsc::Receiver<IncomingEvent>) -> String,
    ) -> Result<()> {
        let Self {
            shutdown,
            mut listeners,
            mut game,
            mut background,
        } = self;
        let (reason, mut outcome) = tokio::select! {
            () = async {
                if let Some(service) = &config.escrow {
                    service.wait_for_exit().await;
                }
            }, if config.escrow.is_some() => (
                "Cfx resource host exited".to_owned(),
                Err(anyhow::anyhow!("Cfx resource host stopped unexpectedly")),
            ),
            Some(result) = listeners.join_next() => (
                "HTTP listener stopped".to_owned(),
                result.context("HTTP listener task failed").flatten(),
            ),
            Some(result) = game.join_next() => (
                "Game transport stopped".to_owned(),
                result.context("game transport task failed").flatten(),
            ),
            reason = watchdog.watch(Lane::Main, run_scripts(scripts, client_events)) => (reason, Ok(())),
            result = tokio::signal::ctrl_c() => (
                "Ctrl+C".to_owned(),
                result.context("could not listen for Ctrl+C"),
            ),
        };
        crate::console::info!("-> Quitting: {reason}");
        shutdown.send_replace(Some(reason));
        while !game.is_empty() {
            tokio::select! {
                Some(result) = game.join_next() => {
                    outcome = outcome.and(result.context("game transport task failed during shutdown").flatten());
                }
                Some(event) = client_events.recv() => {
                    if let IncomingEvent::PlayerDropped(notice) = event {
                        watchdog.run(Lane::Main, || scripts.player_dropped(notice));
                    }
                }
            }
        }
        client_events.close();
        while let Ok(event) = client_events.try_recv() {
            if let IncomingEvent::PlayerDropped(notice) = event {
                watchdog.run(Lane::Main, || scripts.player_dropped(notice));
            }
        }
        watchdog.run(Lane::Main, || scripts.stop_all());
        background.shutdown().await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            match tokio::time::timeout_at(deadline, listeners.join_next()).await {
                Ok(Some(result)) => {
                    outcome = outcome.and(result.context("HTTP listener task failed").flatten());
                }
                Ok(None) => break,
                Err(_) => {
                    listeners.shutdown().await;
                    break;
                }
            }
        }
        outcome
    }
}

#[cfg(test)]
mod shutdown_tests;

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

fn read_resource_console(
    state: &crate::config::SharedStartupState,
) -> Result<(mpsc::Sender<CommandRequest>, mpsc::Receiver<CommandRequest>)> {
    type Console = (
        mpsc::Sender<CommandRequest>,
        crate::config::SharedStartupState,
    );
    static ACTIVE: std::sync::Mutex<Option<Console>> = std::sync::Mutex::new(None);

    let (sender, receiver) = mpsc::channel(QUEUE_CAPACITY);
    let mut active = ACTIVE.lock().unwrap();
    if active.is_none() {
        thread::Builder::new()
            .name("resource-console".to_owned())
            .spawn(|| {
                for line in io::stdin().lock().lines().map_while(Result::ok) {
                    let console = ACTIVE.lock().unwrap().clone();
                    if let Some((console, state)) = console {
                        if !io::IsTerminal::is_terminal(&io::stdin())
                            && !StartupState::read(&state).reads_redirected_console()
                        {
                            continue;
                        }
                        let _ = console.blocking_send(CommandRequest::Terminal(line));
                    }
                }
            })
            .context("could not start resource console")?;
    }
    *active = Some((sender.clone(), Arc::clone(state)));
    Ok((sender, receiver))
}

#[cfg(test)]
mod console_restart_tests;
