use super::*;
use crate::resources::ResourceCatalog;
use std::fs;

#[tokio::test]
async fn http_failure_stops_resources_and_releases_ports() -> Result<()> {
    check_shutdown(true).await
}

#[tokio::test]
async fn transport_failure_stops_resources_and_releases_ports() -> Result<()> {
    check_shutdown(false).await
}

async fn check_shutdown(fail_http: bool) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let mut config = ServerConfig::default();
    config.start_resources = vec!["first".into(), "second".into()];
    config.server_root = root.to_owned();
    for name in &config.start_resources {
        let path = root.join(name);
        fs::create_dir(&path)?;
        fs::write(
            path.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(
            path.join("probe.lua"),
            r#"
            AddEventHandler('onResourceStop', function(name)
                if name == GetCurrentResourceName() then
                    local log = LoadResourceFile(name, 'events.txt') or ''
                    assert(SaveResourceFile(name, 'events.txt', log .. 'stop', -1) == 1)
                end
            end)
        "#,
        )?;
    }
    let mut scripts = ScriptRuntime::start(&ResourceCatalog::discover(root)?, &config)?;
    assert_eq!(scripts.names().count(), 2);
    let watchdog = Monitor::start(config.watchdog)?;
    let (_events, mut client_events) = mpsc::channel(1);
    let (shutdown, mut http_stop) = watch::channel(None);
    let mut game_stop = shutdown.subscribe();
    let tcp = TcpListener::bind("127.0.0.1:0").await?;
    let udp = UdpSocket::bind("127.0.0.1:0").await?;
    let http_address = tcp.local_addr()?;
    let game_address = udp.local_addr()?;
    let mut listeners = JoinSet::new();
    listeners.spawn(async move {
        let _listener = tcp;
        if fail_http {
            anyhow::bail!("injected HTTP failure");
        }
        http_stop.changed().await?;
        anyhow::bail!("secondary HTTP failure")
    });
    let mut game = JoinSet::new();
    game.spawn_blocking(move || {
        let _socket = udp;
        if !fail_http {
            anyhow::bail!("injected transport failure");
        }
        tokio::runtime::Handle::current().block_on(game_stop.changed())?;
        anyhow::bail!("secondary transport failure")
    });
    let result = ServerTasks {
        shutdown,
        listeners,
        game,
        background: JoinSet::new(),
    }
    .supervise(
        &config,
        &watchdog,
        &mut scripts,
        &mut client_events,
        async |_, _| std::future::pending().await,
    );
    let error = tokio::time::timeout(Duration::from_secs(8), result)
        .await?
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        if fail_http {
            "injected HTTP failure"
        } else {
            "injected transport failure"
        }
    );
    for name in &config.start_resources {
        assert_eq!(
            fs::read_to_string(root.join(name).join("events.txt"))?,
            "stop"
        );
    }
    assert_eq!(scripts.names().count(), 0);
    let _tcp = TcpListener::bind(http_address).await?;
    let _udp = UdpSocket::bind(game_address).await?;
    Ok(())
}
