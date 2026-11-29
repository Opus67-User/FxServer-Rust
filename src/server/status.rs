use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::json;

use crate::config::ServerConfig;

#[derive(Clone)]
struct StatusResponses {
    info: Bytes,
    dynamic: Bytes,
}

pub(super) fn router(
    config: &ServerConfig,
    discovered_resources: &[&str],
    started_resources: &[&str],
) -> Router {
    let max_clients = config.max_clients.to_string();
    let info = json!({
        "server": concat!("FxServer-Rust ", env!("CARGO_PKG_VERSION")),
        "resources": started_resources,
        "discoveredResources": discovered_resources,
        "vars": { "sv_maxClients": max_clients },
    });
    let dynamic = json!({
        "hostname": config.hostname,
        "gametype": config.gametype,
        "mapname": config.mapname,
        "clients": 0,
        "sv_maxclients": max_clients,
    });

    Router::new()
        .route(
            "/healthz",
            get(|| async { json_response(Bytes::from_static(b"{\"status\":\"ok\"}")) }),
        )
        .route(
            "/info.json",
            get(|State(responses): State<StatusResponses>| async { json_response(responses.info) }),
        )
        .route(
            "/dynamic.json",
            get(|State(responses): State<StatusResponses>| async {
                json_response(responses.dynamic)
            }),
        )
        .route(
            "/players.json",
            get(|| async { json_response(Bytes::from_static(b"[]")) }),
        )
        .with_state(StatusResponses {
            info: Bytes::from(info.to_string()),
            dynamic: Bytes::from(dynamic.to_string()),
        })
}

fn json_response(body: Bytes) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], body).into_response()
}
