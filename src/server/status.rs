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
use serde::{Serialize, Serializer};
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

#[derive(Serialize)]
struct PlayerStatus<'a> {
    endpoint: &'static str,
    id: u16,
    identifiers: &'a [String],
    name: &'a str,
    ping: i32,
}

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
                let mut bytes = Vec::new();
                let mut serializer = serde_json::Serializer::new(&mut bytes);
                if authenticated {
                    let players = live.sessions.player_status();
                    serializer.collect_seq(players.iter().map(|(id, name, identifier, ping)| {
                        PlayerStatus {
                            endpoint: "127.0.0.1",
                            id: *id,
                            identifiers: std::slice::from_ref(identifier),
                            name,
                            ping: *ping,
                        }
                    }))
                } else {
                    let anonymous = PlayerStatus {
                        endpoint: "127.0.0.1",
                        id: 0,
                        identifiers: &[],
                        name: "Player",
                        ping: 0,
                    };
                    serializer.collect_seq(std::iter::repeat_n(
                        &anonymous,
                        live.sessions.connected_count(),
                    ))
                }
                .expect("player status serializes to JSON");
                Bytes::from(bytes)
            },
        )
    }
}

#[test]
#[ignore = "release performance probe"]
fn p2_profile_sessions_and_status() {
    let sessions = Sessions::new(1024);
    let mut ids = Vec::new();
    for n in 1..=192 {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], n));
        let token = sessions
            .admit(addr.ip(), n.into(), format!("Player \"{n}\""))
            .unwrap();
        ids.push(sessions.connect(addr, &n.to_string(), &token).unwrap().0);
    }
    crate::performance::measure("session_lookup", 51, |_| {
        ids.iter()
            .map(|&id| u64::from(sessions.has_player(id)))
            .sum()
    });
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let status = StatusResponses::new(state, &[], Some(sessions)).0;
    let uri = Uri::from_static("/players.json");
    let headers = HeaderMap::new();
    crate::performance::measure("players_json", 91, |_| {
        let bytes = status.players(&headers, &uri);
        crc32fast::hash(&bytes).into()
    });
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
mod tests;
