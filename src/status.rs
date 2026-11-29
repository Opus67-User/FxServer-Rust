use anyhow::Result;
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
struct Status {
    info: Bytes,
    dynamic: Bytes,
}

pub(crate) fn router(config: &ServerConfig, discovered_resources: Vec<String>) -> Result<Router> {
    let max_clients = config.max_clients.to_string();
    let info = serde_json::to_vec(&json!({
        "server": concat!("FxServer-Rust ", env!("CARGO_PKG_VERSION")),
        "resources": [],
        "discoveredResources": discovered_resources,
        "vars": { "sv_maxClients": max_clients },
    }))?;
    let dynamic = serde_json::to_vec(&json!({
        "hostname": config.hostname,
        "gametype": config.gametype,
        "mapname": config.mapname,
        "clients": 0,
        "sv_maxclients": max_clients,
    }))?;

    Ok(Router::new()
        .route(
            "/healthz",
            get(|| async { json_response(Bytes::from_static(b"{\"status\":\"ok\"}")) }),
        )
        .route(
            "/info.json",
            get(|State(status): State<Status>| async { json_response(status.info) }),
        )
        .route(
            "/dynamic.json",
            get(|State(status): State<Status>| async { json_response(status.dynamic) }),
        )
        .route(
            "/players.json",
            get(|| async { json_response(Bytes::from_static(b"[]")) }),
        )
        .with_state(Status {
            info: Bytes::from(info),
            dynamic: Bytes::from(dynamic),
        }))
}

fn json_response(body: Bytes) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], body).into_response()
}
