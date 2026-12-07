use std::{borrow::Cow, collections::BTreeMap, net::SocketAddr};

use axum::{
    Router,
    body::to_bytes,
    extract::{ConnectInfo, Path, Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::config::{SharedStartupState, StartupState};

use crate::config::OneSyncSettings;

use super::{client_resources, sessions::Sessions};

const MAX_REQUEST_BYTES: usize = 100 * 1024;
const TOKEN_HEADER: &str = "x-citizenfx-token";
const SESSION_UNAVAILABLE: &str =
    "FxServer-Rust detected your FiveM client, but game sessions are not available yet.";

type Fields<'a> = BTreeMap<Cow<'a, str>, Cow<'a, str>>;

#[derive(Clone)]
struct ClientState {
    sessions: Option<Sessions>,
    file_server: String,
    onesync: Option<OneSyncSettings>,
    custom_resources: watch::Receiver<client_resources::CustomResources>,
    startup: SharedStartupState,
}

pub(super) fn router(
    sessions: Option<Sessions>,
    address: SocketAddr,
    onesync: Option<OneSyncSettings>,
    custom_resources: watch::Receiver<client_resources::CustomResources>,
    startup: SharedStartupState,
) -> Router {
    Router::new()
        .route("/client", any(handle))
        .route("/files/{resource}/{file}", get(download))
        .with_state(ClientState {
            sessions,
            file_server: format!("http://{address}/files"),
            onesync,
            custom_resources,
            startup,
        })
}

async fn handle(State(state): State<ClientState>, request: Request) -> Response {
    if request.method() != Method::POST {
        return (StatusCode::METHOD_NOT_ALLOWED, "/client is POST only").into_response();
    }
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied();
    let local_session = state
        .sessions
        .as_ref()
        .zip(peer)
        .filter(|(_, ConnectInfo(peer))| {
            peer.ip().to_canonical().is_loopback()
                && !request.headers().contains_key(header::ORIGIN)
        });
    let config_token = request.headers().get(TOKEN_HEADER).cloned();
    let Ok(body) = to_bytes(request.into_body(), MAX_REQUEST_BYTES).await else {
        return error("POST data too big").to_string().into_response();
    };

    let mut fields = BTreeMap::new();
    for (name, value) in form_urlencoded::parse(&body) {
        fields.entry(name).or_insert(value);
    }

    let (value, line_ending) = match field(&fields, "method") {
        Some("initConnect") => (init_connect(&fields, local_session, state.onesync), "\r\n"),
        Some("getEndpoints") => {
            let value = match field(&fields, "token") {
                Some(token) => match local_session {
                    Some((sessions, ConnectInfo(peer)))
                        if sessions.authorizes_http(peer.ip(), token) =>
                    {
                        json!([])
                    }
                    _ => Value::Bool(false),
                },
                None => error("fields missing"),
            };
            (value, "\r\n")
        }
        Some("getConfiguration") => {
            let value = match (
                local_session,
                config_token.as_ref().and_then(|token| token.to_str().ok()),
            ) {
                (Some((sessions, ConnectInfo(peer))), Some(token))
                    if sessions.authorizes_http(peer.ip(), token) =>
                {
                    client_resources::configuration(
                        &state.file_server,
                        field(&fields, "resources"),
                        state.onesync.is_some(),
                        &state.custom_resources.borrow(),
                        &StartupState::read(&state.startup).file_servers,
                    )
                }
                _ => error("Invalid client."),
            };
            (value, "\r\n")
        }
        None => (error("missing method"), ""),
        Some(_) => (error("invalid method"), ""),
    };
    format!("{value}{line_ending}").into_response()
}

fn init_connect(
    fields: &Fields<'_>,
    local_session: Option<(&Sessions, ConnectInfo<SocketAddr>)>,
    onesync: Option<OneSyncSettings>,
) -> Value {
    let (Some(name), Some(guid), Some(version)) = (
        field(fields, "name"),
        field(fields, "guid"),
        field(fields, "protocol"),
    ) else {
        return error("fields missing");
    };
    if protocol(version) < 12 {
        return error(concat!(
            "Client/server version mismatch. Restart your game client to update. ",
            "If that did not help, this server is using too new a version for the current game client."
        ));
    }
    let game = field(fields, "gameName").unwrap_or_default();
    if !matches!(game, "" | "gta5") {
        return error(format!("Client/Server game mismatch: {game}/gta5"));
    }
    let Some((sessions, ConnectInfo(peer))) = local_session else {
        return error(SESSION_UNAVAILABLE);
    };
    let Ok(guid) = guid.parse::<u64>() else {
        return error("Invalid client GUID.");
    };
    let name: String = name
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect();
    if name.trim().is_empty() {
        return error("Parsing name failed.");
    }

    match sessions.admit(peer.ip(), guid, name) {
        Ok(token) => json!({
            "protocol": 5,
            "bitVersion": 0x202501010000_u64,
            "pure": 0,
            "sH": false,
            "enhancedHostSupport": false,
            "onesync": onesync.is_some(),
            "onesync_big": false,
            "onesync_lh": onesync.is_some_and(|settings| settings.extended_ids),
            "onesync_population": onesync.is_some_and(|settings| settings.population),
            "token": token,
            "gamename": game,
            "netlibVersion": 2,
            "maxClients": sessions.capacity(),
        }),
        Err(reason) => error(reason),
    }
}

async fn download(
    State(state): State<ClientState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((resource, file)): Path<(String, String)>,
    request: Request,
) -> Response {
    let authorized = !request.headers().contains_key(header::ORIGIN)
        && state.sessions.as_ref().is_some_and(|sessions| {
            request
                .headers()
                .get(TOKEN_HEADER)
                .and_then(|token| token.to_str().ok())
                .is_some_and(|token| sessions.authorizes_http(peer.ip(), token))
        });
    if !authorized {
        return StatusCode::FORBIDDEN.into_response();
    }
    match client_resources::download(&resource, &file, &state.custom_resources.borrow()) {
        Some(content) => (
            [(header::CONTENT_TYPE, "application/octet-stream")],
            content,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn field<'a>(fields: &'a Fields<'_>, name: &str) -> Option<&'a str> {
    fields.get(name).map(Cow::as_ref)
}

fn error(message: impl AsRef<str>) -> Value {
    json!({ "error": message.as_ref() })
}

fn protocol(value: &str) -> i32 {
    let value = value.trim_start_matches(|character: char| character.is_ascii_whitespace());
    let (sign, digits) = match value.as_bytes().first() {
        Some(b'-') => (-1, &value.as_bytes()[1..]),
        Some(b'+') => (1, &value.as_bytes()[1..]),
        _ => (1, value.as_bytes()),
    };
    digits
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .fold(0_i32, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(i32::from(digit - b'0'))
        })
        .saturating_mul(sign)
}
