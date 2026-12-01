use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, Version, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use serde_json::json;

use super::{client, discovery::Discovery};
use crate::{
    config::{SharedStartupState, StartupState},
    hash::rage_hash,
};

#[derive(Clone)]
struct StatusResponses {
    info: Bytes,
    dynamic: Bytes,
}

impl StatusResponses {
    fn new(state: SharedStartupState, started_resources: &[&str]) -> (Self, Discovery) {
        let resources = std::iter::once("hardcap")
            .chain(
                started_resources
                    .iter()
                    .copied()
                    .filter(|&name| name != "hardcap"),
            )
            .collect::<Vec<_>>();
        let state = StartupState::read(&state);
        let mut info = json!({
            "server": concat!("FxServer-Rust ", env!("CARGO_PKG_VERSION")),
            "enhancedHostSupport": true,
            "enforceSteamAuth": state.text_convar("sv_enforcesteamauth") == "true",
            "resources": resources,
            "vars": state.server_info(),
            "version": 0,
        });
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
            },
            discovery,
        )
    }
}

pub(super) fn router(state: SharedStartupState, started_resources: &[&str]) -> (Router, Discovery) {
    let (responses, discovery) = StatusResponses::new(state, started_resources);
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
        .route("/client", any(client::handle))
        .fallback(stock_status)
        .with_state(responses);
    (app, discovery)
}

async fn stock_status(
    State(responses): State<StatusResponses>,
    uri: Uri,
    method: Method,
    version: Version,
    headers: HeaderMap,
) -> Response {
    let (status, body) = if has_prefix(uri.path(), "/info.json") {
        (StatusCode::OK, responses.info)
    } else if has_prefix(uri.path(), "/dynamic.json") {
        (StatusCode::OK, responses.dynamic)
    } else if has_prefix(uri.path(), "/players.json") {
        (StatusCode::OK, Bytes::from_static(b"[]"))
    } else {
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
    let body = if version == Version::HTTP_11 && method != Method::HEAD && !identity_transfer {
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
        HeaderValue::from_static(if keep_alive { "keep-alive" } else { "close" }),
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
        let (responses, _) =
            StatusResponses::new(StartupState::new(&config), &["beta", "hardcap", "alpha"]);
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

    #[tokio::test]
    async fn serves_case_insensitive_status_prefixes_with_stock_framing() -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let config = crate::config::ServerConfig::default();
        let (app, _) = router(StartupState::new(&config), &[]);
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
}
