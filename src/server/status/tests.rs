use super::*;
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

#[test]
fn serializes_fxserver_status_and_links_the_version_fields() -> anyhow::Result<()> {
    let config = crate::config::ServerConfig::default();
    let (responses, _) = StatusResponses::new(
        StartupState::new(&config),
        &["beta", "hardcap", "alpha"],
        None,
    );
    let mut info: Value = serde_json::from_slice(&responses.info)?;
    let dynamic: Value = serde_json::from_slice(&responses.dynamic)?;

    assert_eq!(info["resources"], json!(["hardcap", "beta", "alpha"]));
    assert_eq!(info["enhancedHostSupport"], true);
    assert_eq!(info["enforceSteamAuth"], false);
    assert_eq!(info["vars"]["sv_maxClients"], "30");
    assert_eq!(info["vars"]["gamename"], "gta5");
    assert!(
        !info
            .as_object()
            .unwrap()
            .contains_key("discoveredResources")
    );
    let version = info["version"].as_u64().unwrap();
    assert_eq!(dynamic["iv"], version.to_string());
    assert_eq!(dynamic["clients"], 0);
    assert_eq!(dynamic["hostname"], "default FXServer");
    assert_eq!(dynamic["gametype"], "");
    assert_eq!(dynamic["mapname"], "");
    assert_eq!(dynamic["sv_maxclients"], "30");
    info["version"] = json!(0);
    assert_eq!(
        version,
        u64::from(rage_hash(info.to_string().bytes()) & 0x7fff_ffff)
    );
    Ok(())
}

#[test]
fn reports_udp_status_with_connected_names_and_configured_privacy() -> anyhow::Result<()> {
    let config = crate::config::ServerConfig::default();
    let state = StartupState::new(&config);
    let mut state = state.write().unwrap();
    let sessions = Sessions::new(2);
    let peer: SocketAddr = "127.0.0.1:30121".parse()?;
    let token = sessions.admit(peer.ip(), 42, "Test Player".into()).unwrap();
    sessions.connect(peer, "42", &token).unwrap();
    let discovery = Discovery::new("Server", "", "", "2".into(), 1).with_sessions(Some(sessions));
    let query = b"\xff\xff\xff\xffgetstatus";
    assert_eq!(discovery.response(query, peer.ip()), None);
    state.set_convar(b"sv_enableGetStatus", b"true");
    let discovery = discovery.with_getstatus(&state);
    assert!(discovery.response(query, peer.ip()).unwrap().starts_with(
        b"\xff\xff\xff\xffstatusResponse\n\\sv_maxclients\\2\\clients\\1\n0 0 \"Test Player\"\n"
    ));
    state.set_convar(b"sv_returnClientsListInGetStatus", b"false");
    let discovery = discovery.with_getstatus(&state);
    assert!(
        !discovery
            .response(query, peer.ip())
            .unwrap()
            .windows(4)
            .any(|window| window == b"0 0 ")
    );
    assert_eq!(discovery.response(query, "192.0.2.1".parse()?), None);
    Ok(())
}

#[test]
fn reports_connected_players_and_discovery_counts() -> anyhow::Result<()> {
    let config = crate::config::ServerConfig::default();
    let sessions = Sessions::new(2);
    let (responses, discovery) =
        StatusResponses::new(StartupState::new(&config), &[], Some(sessions.clone()));
    let peer: std::net::SocketAddr = "127.0.0.1:30121".parse()?;
    let token = sessions.admit(peer.ip(), 42, "First".into()).unwrap();
    let uri = "/players.json".parse()?;
    let headers = HeaderMap::new();
    let now = Instant::now();
    assert_eq!(responses.players_at(&headers, &uri, now), "[]");
    let (id, _) = sessions.connect(peer, "42", &token).unwrap();
    let first = now + Duration::from_secs(1);
    assert_eq!(
        responses.players_at(&headers, &uri, first - Duration::from_millis(1)),
        "[]"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&responses.players_at(&headers, &uri, first))?,
        json!([{ "id": 0, "name": "Player", "identifiers": [],
            "endpoint": "127.0.0.1", "ping": 0 }])
    );
    let dynamic = responses.dynamic();
    assert_eq!(serde_json::from_slice::<Value>(&dynamic)?["clients"], 1);
    assert_eq!(responses.dynamic().as_ptr(), dynamic.as_ptr());
    assert!(
        discovery
            .response(b"\xff\xff\xff\xffgetinfo xyz", peer.ip())
            .unwrap()
            .windows(b"\\clients\\1\\challenge".len())
            .any(|field| field == b"\\clients\\1\\challenge")
    );
    let second_peer: SocketAddr = "127.0.0.1:30122".parse()?;
    let token = sessions
        .admit(second_peer.ip(), 43, "Second".into())
        .unwrap();
    let (second_id, _) = sessions.connect(second_peer, "43", &token).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&responses.dynamic())?["clients"],
        2
    );
    sessions.disconnect(second_peer, second_id);
    assert_eq!(responses.dynamic(), dynamic);
    sessions.disconnect(peer, id);
    assert_eq!(
        serde_json::from_slice::<Value>(&responses.dynamic())?["clients"],
        0
    );
    let second = first + Duration::from_secs(1);
    assert_ne!(
        responses.players_at(&headers, &uri, second - Duration::from_millis(1)),
        "[]"
    );
    assert_eq!(responses.players_at(&headers, &uri, second), "[]");
    Ok(())
}

#[tokio::test]
async fn serves_case_insensitive_status_prefixes_with_stock_framing() -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let config = crate::config::ServerConfig::default();
    let (app, _, _publisher) = router(StartupState::new(&config), &[], None, PeerBlocks::default());
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let response = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let mut stream = TcpStream::connect(address)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(
            b"POST /PLAYERS.JSONsuffix?query=1 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response)
    })
    .await;
    server.abort();
    let response = response??;

    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(
        headers
            .lines()
            .any(|line| line == "transfer-encoding: chunked")
    );
    assert!(
        !headers
            .lines()
            .any(|line| line.starts_with("content-type:"))
    );
    assert_eq!(body, "2\r\n[]\r\n0\r\n\r\n");
    Ok(())
}

#[tokio::test]
async fn applies_live_request_paranoia_and_closes_only_the_selected_routes() -> anyhow::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let config = crate::config::ServerConfig::default();
    let startup = StartupState::new(&config);
    let (app, _, _publisher) = router(startup.clone(), &[], None, PeerBlocks::default());
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        for (setting, headers, rejected, closes) in [
            (None, "Via: proxy\r\n", false, false),
            (Some("1"), "Via: proxy\r\n", true, false),
            (None, "Upgrade-Insecure-Requests: 1\r\n", false, false),
            (None, "Via:\r\nVia: proxy\r\n", false, false),
            (Some("4294967298"), "Upgrade-Insecure-Requests: 1\r\n", true, false),
            (Some("3"), "Via: proxy\r\n", true, true),
            (Some("invalid"), "Via: proxy\r\n", true, true),
            (None, "Via:\r\nUpgrade-Insecure-Requests:\r\n", false, false),
        ] {
            if let Some(setting) = setting {
                StartupState::write(&startup)
                    .set_convar(b"sv_requestParanoia", setting.as_bytes());
            }
            for path in ["/INFO.JSONsuffix?query=1", "/dynamic.json", "/players.json"] {
                let mut stream = tokio::net::TcpStream::connect(address).await?;
                let request = format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n{headers}\r\n"
                );
                stream.write_all(request.as_bytes()).await?;
                let mut response = Vec::new();
                loop {
                    assert_ne!(stream.read_buf(&mut response).await?, 0);
                    if response.ends_with(b"0\r\n\r\n") {
                        break;
                    }
                }
                if rejected {
                    assert!(response.starts_with(b"HTTP/1.1 403 Forbidden\r\n"));
                    assert!(response.ends_with(b"5\r\nNope.\r\n0\r\n\r\n"));
                } else {
                    assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
                }
                if closes && path != "/dynamic.json" {
                    assert_eq!(stream.read(&mut [0]).await?, 0);
                } else {
                    stream.write_all(request.as_bytes()).await?;
                    assert_ne!(stream.read(&mut [0]).await?, 0);
                }
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await;
    server.abort();
    result?
}

#[tokio::test]
async fn a_rejected_ipv6_peer_can_reuse_its_connection_but_cannot_reconnect() -> anyhow::Result<()>
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("[::1]:0").await?;
    let address = listener.local_addr()?;
    let startup = StartupState::new(&crate::config::ServerConfig::default());
    let blocks = PeerBlocks::default();
    let (app, _, _publisher) = router(startup.clone(), &[], None, blocks.clone());
    let listener = blocks.listener(listener, startup.clone());
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    use axum::serve::ListenerExt;
    let server = tokio::spawn(async move { axum::serve(listener.tap_io(|_| {}), app).await });
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        StartupState::write(&startup).set_convar(b"sv_requestParanoia", b"1");
        let mut first = tokio::net::TcpStream::connect(address).await?;
        first
            .write_all(b"GET /dynamic.json HTTP/1.1\r\nHost: localhost\r\nVia: proxy\r\n\r\n")
            .await?;
        let mut response = Vec::new();
        while !response.ends_with(b"0\r\n\r\n") {
            assert_ne!(first.read_buf(&mut response).await?, 0);
        }
        assert!(response.starts_with(b"HTTP/1.1 403 Forbidden\r\n"));

        let mut second = tokio::net::TcpStream::connect(address).await?;
        match second.read(&mut [0]).await {
            Ok(0) => {}
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("expected dropped connection, got {other:?}"),
        }

        let request = b"GET /dynamic.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        first.write_all(request).await?;
        response.clear();
        first.read_to_end(&mut response).await?;
        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));

        StartupState::write(&startup).set_convar(b"sv_proxyIPRanges", b"::1/128");
        let mut exempt = tokio::net::TcpStream::connect(address).await?;
        exempt.write_all(request).await?;
        response.clear();
        exempt.read_to_end(&mut response).await?;
        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
        Ok::<_, anyhow::Error>(())
    })
    .await;
    server.abort();
    result?
}

#[test]
fn players_refill_one_request_per_quarter_second() {
    let startup = StartupState::new(&Default::default());
    let mut state = StartupState::write(&startup);
    state.set_convar(b"sv_proxyIPRanges", b"");
    let mut limits = PlayerLimits::default();
    let peer = IpAddr::from([127, 0, 0, 1]);
    let now = Instant::now();
    for _ in 0..10 {
        assert!(matches!(
            limits.check(peer, &state, now),
            PlayerDecision::Allow
        ));
    }
    for ms in [0, 249] {
        assert!(matches!(
            limits.check(peer, &state, now + Duration::from_millis(ms)),
            PlayerDecision::Reject
        ));
    }
    let next = now + Duration::from_millis(250);
    assert!(matches!(
        limits.check(peer, &state, next),
        PlayerDecision::Allow
    ));
    assert!(matches!(
        limits.check(peer, &state, next),
        PlayerDecision::Reject
    ));
    assert!(matches!(
        limits.check(IpAddr::from([127, 0, 0, 2]), &state, next),
        PlayerDecision::Allow
    ));
}

#[tokio::test]
async fn players_limit_precedes_auth_and_proxy_keeps_anonymous_view() -> anyhow::Result<()> {
    use tower::ServiceExt;
    let state = StartupState::new(&Default::default());
    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"");
    StartupState::write(&state).set_convar(b"ratelimiter_http_players_rate", b"0.02");
    StartupState::write(&state).set_players_token(crate::config::PlayersToken::new("fixture"));
    let sessions = Sessions::new(128);
    for i in 1..=128u64 {
        let peer = SocketAddr::from(([127, 0, 0, 1], 2000 + i as u16));
        let token = sessions.admit(peer.ip(), i, format!("Private{i}")).unwrap();
        sessions.connect(peer, &i.to_string(), &token).unwrap();
    }
    let (app, _, _publisher) = router(state.clone(), &[], Some(sessions), PeerBlocks::default());
    let request = |port, path: &'static str| {
        let app = app.clone();
        async move {
            let req = Request::builder()
                .uri(path)
                .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], port))))
                .body(Body::empty())
                .unwrap();
            let res = app.oneshot(req).await.unwrap();
            (
                res.status(),
                axum::body::to_bytes(res.into_body(), usize::MAX)
                    .await
                    .unwrap(),
            )
        }
    };
    let path = "/players.json";
    let token_path = "/players.json?token=fixture";
    for port in 1000..1010 {
        assert_eq!(request(port, path).await.0, StatusCode::OK);
    }
    let (status, body) = request(1010, token_path).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body, "Rate limit exceeded.");
    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"127.0.0.1/32");
    let public = request(1012, path).await.1;
    let rows = serde_json::from_slice::<Vec<Value>>(&public)?;
    assert_eq!(rows.len(), 128);
    assert!(
        rows.iter().all(|v| *v
            == json!({"id":0,"name":"Player","identifiers":[],"ping":0,"endpoint":"127.0.0.1"}))
    );
    let private = request(1012, token_path).await.1;
    let rows = serde_json::from_slice::<Vec<Value>>(&private)?;
    assert_eq!(rows.len(), 128);
    assert!(
        rows.iter()
            .all(|v| v["name"].as_str().unwrap().starts_with("Private"))
    );
    assert_eq!(public, request(1012, path).await.1);
    StartupState::write(&state).set_players_token(crate::config::PlayersToken::new("replacement"));
    assert_eq!(public, request(1012, token_path).await.1);
    Ok(())
}
