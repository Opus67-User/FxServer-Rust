use std::{
    net::SocketAddr,
    sync::{Arc, RwLock},
};

use axum::{
    Extension, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, Version, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::{
    client_resources::SPAWN_RESOURCE, discovery::Discovery, endpoints::PeerBlocks,
    sessions::Sessions,
};
use crate::{
    config::{SharedStartupState, StartupState},
    hash::rage_hash,
};

struct StatusRoutes {
    startup: SharedStartupState,
    peer_blocks: PeerBlocks,
    responses: watch::Receiver<StatusResponses>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusRoute {
    Info,
    Dynamic,
    Players,
}

impl StatusRoute {
    fn from_path(path: &str) -> Option<Self> {
        [
            ("/info.json", Self::Info),
            ("/dynamic.json", Self::Dynamic),
            ("/players.json", Self::Players),
        ]
        .into_iter()
        .find_map(|(prefix, route)| has_prefix(path, prefix).then_some(route))
    }

    fn rejection_level(headers: &HeaderMap, state: &SharedStartupState) -> Option<i32> {
        let nonempty = |name| headers.get(name).is_some_and(|value| !value.is_empty());
        let threshold = if nonempty("via") {
            1
        } else if nonempty("upgrade-insecure-requests") {
            2
        } else {
            return None;
        };
        let level = StartupState::read(state).request_paranoia();
        (level >= threshold).then_some(level)
    }
}

#[derive(Clone)]
pub(super) struct StatusResponses {
    info: Bytes,
    dynamic: Bytes,
    live: Option<Arc<LiveStatus>>,
}

struct LiveStatus {
    dynamic: Value,
    rendered: RwLock<Option<(usize, Bytes)>>,
    sessions: Sessions,
    state: SharedStartupState,
}

pub(super) struct ResourceStatusPublisher {
    responses: watch::Sender<StatusResponses>,
    discovery: Discovery,
    state: SharedStartupState,
    sessions: Option<Sessions>,
    names: Vec<String>,
    status_revision: u64,
}

impl ResourceStatusPublisher {
    pub(super) fn listing_snapshot(&self) -> watch::Receiver<StatusResponses> {
        self.responses.subscribe()
    }

    pub(super) fn publish(&mut self, names: &[&str]) {
        let revision = StartupState::read(&self.state).status_revision();
        if revision == self.status_revision
            && self
                .names
                .iter()
                .map(String::as_str)
                .eq(names.iter().copied())
        {
            return;
        }
        self.status_revision = revision;
        self.names = names.iter().map(|name| (*name).to_owned()).collect();
        let (responses, discovery) =
            StatusResponses::new(self.state.clone(), names, self.sessions.clone());
        self.discovery.replace_status(&discovery);
        self.responses.send_replace(responses);
    }
}

impl StatusResponses {
    fn new(
        state: SharedStartupState,
        started_resources: &[&str],
        sessions: Option<Sessions>,
    ) -> (Self, Discovery) {
        let shared_state = state.clone();
        let state = StartupState::read(&state);
        let include_spawn = sessions.is_some() && state.local_builtin_resources;
        let resources =
            std::iter::once("hardcap")
                .chain(include_spawn.then_some(SPAWN_RESOURCE))
                .chain(started_resources.iter().copied().filter(|&name| {
                    name != "hardcap" && !(include_spawn && name == SPAWN_RESOURCE)
                }))
                .collect::<Vec<_>>();
        let mut info = json!({
            "server": concat!("FxServer-Rust ", env!("CARGO_PKG_VERSION")),
            "enhancedHostSupport": true,
            "enforceSteamAuth": state.text_convar("sv_enforcesteamauth") == "true",
            "resources": resources,
            "vars": state.server_info().into_iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case("sv_hostname")
                    && !name.eq_ignore_ascii_case("sv_infoVersion"))
                .collect::<std::collections::BTreeMap<_, _>>(),
            "version": 0,
        });
        if let Some(icon) = &state.server_icon {
            info["icon"] = json!(icon);
        }
        let version = rage_hash(info.to_string().bytes()) & 0x7fff_ffff;
        info["version"] = json!(version);
        let hostname = state.text_convar("sv_hostname");
        let gametype = state.text_convar("gametype");
        let mapname = state.text_convar("mapname");
        let max_clients = state.text_convar("sv_maxclients");
        let discovery = Discovery::new(
            &hostname,
            &gametype,
            &mapname,
            max_clients.clone(),
            version as i32,
        );
        let discovery = discovery
            .with_sessions(sessions.clone())
            .with_getstatus(&state);
        let dynamic = json!({
            "hostname": hostname,
            "gametype": gametype,
            "mapname": mapname,
            "clients": 0,
            "iv": version.to_string(),
            "sv_maxclients": max_clients,
        });
        (
            Self {
                info: Bytes::from(info.to_string()),
                dynamic: Bytes::from(dynamic.to_string()),
                live: sessions.map(|sessions| {
                    Arc::new(LiveStatus {
                        dynamic,
                        rendered: RwLock::new(None),
                        sessions,
                        state: shared_state,
                    })
                }),
            },
            discovery,
        )
    }

    fn dynamic(&self) -> Bytes {
        let Some(live) = &self.live else {
            return self.dynamic.clone();
        };
        let count = live.sessions.connected_count();
        if count == 0 {
            return self.dynamic.clone();
        }

        if let Some((cached_count, body)) = &*live.rendered.read().unwrap()
            && *cached_count == count
        {
            return body.clone();
        }

        let mut value = live.dynamic.clone();
        value["clients"] = json!(count);
        let body = Bytes::from(value.to_string());
        *live.rendered.write().unwrap() = Some((count, body.clone()));
        body
    }

    pub(super) fn fallback_data(&self) -> Value {
        let json_value = |body: Bytes| serde_json::from_slice::<Value>(&body).expect("status JSON");
        json!({
            "info": json_value(self.info.clone()),
            "dynamic": json_value(self.dynamic()),
            "players": json_value(self.players(&HeaderMap::new(), &Uri::from_static("/players.json"))),
        })
    }

    fn players(&self, headers: &HeaderMap, uri: &Uri) -> Bytes {
        self.live.as_ref().map_or_else(
            || Bytes::from_static(b"[]"),
            |live| {
                let state = StartupState::read(&live.state);
                let authenticated = headers
                    .get("x-players-token")
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|token| state.authorizes_players_view(token))
                    || uri
                        .query()
                        .and_then(|query| {
                            form_urlencoded::parse(query.as_bytes())
                                .find(|(name, _)| name == "token")
                        })
                        .is_some_and(|(_, token)| state.authorizes_players_view(&token));
                drop(state);
                let players = if authenticated {
                    live.sessions
                        .player_status()
                        .into_iter()
                        .map(|(id, name, identifier, ping)| {
                            json!({ "id": id, "name": name, "identifiers": [identifier],
                                "endpoint": "127.0.0.1", "ping": ping })
                        })
                        .collect::<Vec<_>>()
                } else {
                    vec![
                        json!({ "id": 0, "name": "Player", "identifiers": [],
                        "endpoint": "127.0.0.1", "ping": 0 });
                        live.sessions.connected_count()
                    ]
                };
                Bytes::from(json!(players).to_string())
            },
        )
    }
}

pub(super) fn router(
    state: SharedStartupState,
    started_resources: &[&str],
    sessions: Option<Sessions>,
    peer_blocks: PeerBlocks,
) -> (Router, Discovery, ResourceStatusPublisher) {
    let (responses, discovery) =
        StatusResponses::new(state.clone(), started_resources, sessions.clone());
    let (responses, receiver) = watch::channel(responses);
    let state_for_perf = state.clone();
    let profile = state.clone();
    let app = Router::new()
        .route(
            "/healthz",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    "{\"status\":\"ok\"}",
                )
            }),
        )
        .route(
            "/perf",
            any(
                move |ConnectInfo(peer): ConnectInfo<SocketAddr>,
                      Extension(endpoint): Extension<Arc<super::HttpEndpoint>>,
                      headers: HeaderMap| {
                    let state = state_for_perf.clone();
                    async move {
                        crate::metrics::serve(&state, peer.ip(), endpoint.local.ip(), &headers)
                    }
                },
            ),
        )
        .route(
            "/profileData.json",
            any(move |uri: Uri| async move { profile_data(&profile, &uri) }),
        )
        .fallback(stock_status)
        .with_state(Arc::new(StatusRoutes {
            startup: state.clone(),
            peer_blocks,
            responses: receiver,
        }));
    let status_revision = StartupState::read(&state).status_revision();
    let publisher = ResourceStatusPublisher {
        responses,
        discovery: discovery.clone(),
        status_revision,
        state,
        sessions,
        names: started_resources
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
    };
    (app, discovery, publisher)
}

fn profile_data(state: &SharedStartupState, uri: &Uri) -> Response {
    let startup = StartupState::read(state);
    let token = uri.query().and_then(|query| {
        form_urlencoded::parse(query.as_bytes())
            .find_map(|(name, token)| (name == "token").then_some(token))
    });
    if !startup.authorizes_profile_view(token.as_deref()) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let Some(profile) = startup.profiler.published() else {
        return (StatusCode::NOT_FOUND, "[]").into_response();
    };
    ([(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], profile).into_response()
}

fn server_root(state: &SharedStartupState) -> Response {
    let base = StartupState::read(state).text_convar("web_baseUrl");
    if let Some((host, _)) = base.split_once(".users.cfx.re")
        && let Some((_, code)) = host.rsplit_once('-')
        && !code.is_empty()
        && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && let Ok(location) = HeaderValue::from_str(&format!("https://cfx.re/join/{code}"))
    {
        return (
            StatusCode::FOUND,
            [(header::LOCATION, location)],
            Body::from("Redirecting..."),
        )
            .into_response();
    }
    let version = concat!("FxServer-Rust ", env!("CARGO_PKG_VERSION"));
    Body::from(json!({"version": version}).to_string()).into_response()
}

async fn stock_status(State(routes): State<Arc<StatusRoutes>>, request: Request) -> Response {
    let (parts, request_body) = request.into_parts();
    let uri = &parts.uri;
    if uri.path() == "/" && uri.query().is_none() {
        return server_root(&routes.startup);
    }
    let headers = &parts.headers;
    let mut close = false;
    let (status, body) = if let Some(route) = StatusRoute::from_path(uri.path()) {
        if let Some(level) = StatusRoute::rejection_level(headers, &routes.startup) {
            if let Some(ConnectInfo(peer)) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
                routes.peer_blocks.block(peer.ip());
            }
            close = level >= 3 && route != StatusRoute::Dynamic;
            (StatusCode::FORBIDDEN, Bytes::from_static(b"Nope."))
        } else {
            let body = match route {
                StatusRoute::Info => routes.responses.borrow().info.clone(),
                StatusRoute::Dynamic => {
                    let responses = routes.responses.borrow().clone();
                    responses.dynamic()
                }
                StatusRoute::Players => {
                    let responses = routes.responses.borrow().clone();
                    responses.players(headers, uri)
                }
            };
            (StatusCode::OK, body)
        }
    } else {
        if let Some(response) = super::resource_http::handle(&parts, request_body).await {
            return response;
        }
        let target = uri
            .path_and_query()
            .map_or(uri.path(), |path| path.as_str());
        (
            StatusCode::NOT_FOUND,
            Bytes::from(format!("Route {target} not found.")),
        )
    };
    let identity_transfer = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| host.contains("rockstargames.com"));
    let body = Body::from(body);
    let body = if parts.version == Version::HTTP_11
        && parts.method != Method::HEAD
        && !identity_transfer
    {
        Body::from_stream(body.into_data_stream())
    } else {
        body
    };
    let mut response = (status, body).into_response();
    let response_headers = response.headers_mut();
    let keep_alive = headers.get(header::CONNECTION).is_none_or(|value| {
        let value = value.as_bytes();
        b"keep-alive"
            .get(..value.len())
            .is_some_and(|prefix| value.eq_ignore_ascii_case(prefix))
    });
    response_headers.insert(
        header::CONNECTION,
        HeaderValue::from_static(if keep_alive && !close {
            "keep-alive"
        } else {
            "close"
        }),
    );
    response
}

fn has_prefix(path: &str, prefix: &str) -> bool {
    path.as_bytes()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests {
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
        let discovery =
            Discovery::new("Server", "", "", "2".into(), 1).with_sessions(Some(sessions));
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
        assert_eq!(responses.players(&headers, &uri), "[]");
        let (id, _) = sessions.connect(peer, "42", &token).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&responses.players(&headers, &uri))?,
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
        assert_eq!(responses.players(&headers, &uri), "[]");
        Ok(())
    }

    #[tokio::test]
    async fn serves_case_insensitive_status_prefixes_with_stock_framing() -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let config = crate::config::ServerConfig::default();
        let (app, _, _publisher) =
            router(StartupState::new(&config), &[], None, PeerBlocks::default());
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
    async fn applies_live_request_paranoia_and_closes_only_the_selected_routes()
    -> anyhow::Result<()> {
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
    async fn a_rejected_ipv6_peer_can_reuse_its_connection_but_cannot_reconnect()
    -> anyhow::Result<()> {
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

            let request =
                b"GET /dynamic.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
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
}
