mod ticket;

use std::{
    borrow::Cow, collections::BTreeMap, convert::Infallible, net::SocketAddr, sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{ConnectInfo, Path, Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use futures_util::{StreamExt, stream};
use serde_json::{Map, Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep, sleep_until},
};

use crate::{
    config::{OneSyncSettings, SharedStartupState, StartupState, console_bool},
    scripting::txadmin::Intercom,
};

use super::{
    client_resources,
    script_events::{ConnectionNotice, ConnectionRequest, IncomingEvent},
    sessions::{ConnectingPlayerGuard, PlayerIdentity, Sessions},
};

const TOKEN_HEADER: &str = "x-citizenfx-token";
const SESSION_UNAVAILABLE: &str =
    "FxServer-Rust detected your FiveM client, but game sessions are not available yet.";

type Fields<'a> = BTreeMap<Cow<'a, str>, Cow<'a, str>>;

struct ClientState {
    verifier: Option<Arc<ticket::Verifier>>,
    sessions: Option<Sessions>,
    file_server: String,
    onesync: Option<OneSyncSettings>,
    custom_resources: watch::Receiver<client_resources::CustomResources>,
    startup: SharedStartupState,
    txadmin: Option<Intercom>,
}

pub(super) fn router(
    sessions: Option<Sessions>,
    address: SocketAddr,
    onesync: Option<OneSyncSettings>,
    custom_resources: watch::Receiver<client_resources::CustomResources>,
    startup: SharedStartupState,
    txadmin: Option<Intercom>,
) -> Router {
    Router::new()
        .route("/client", any(handle))
        .route("/files/{resource}/{file}", get(download))
        .with_state(Arc::new(ClientState {
            verifier: ticket::Verifier::configured().map(Arc::new),
            sessions,
            file_server: if address.ip().is_unspecified() {
                "https://%s/files".into()
            } else {
                format!("http://{address}/files")
            },
            onesync,
            custom_resources,
            startup,
            txadmin,
        }))
}

async fn handle(State(state): State<Arc<ClientState>>, request: Request) -> Response {
    if request.method() != Method::POST {
        return (StatusCode::METHOD_NOT_ALLOWED, "/client is POST only").into_response();
    }
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied();
    let local_session =
        state
            .sessions
            .as_ref()
            .zip(peer)
            .filter(|(sessions, ConnectInfo(peer))| {
                sessions.allows_peer(peer.ip()) && !request.headers().contains_key(header::ORIGIN)
            });
    let admission_events = request
        .extensions()
        .get::<Arc<super::HttpEndpoint>>()
        .map(|endpoint| endpoint.incoming.clone());
    let config_token = request.headers().get(TOKEN_HEADER).cloned();
    let buffer_limit = StartupState::read(&state.startup)
        .max_client_endpoint_request_size()
        .max(crate::config::DEFAULT_MAX_CLIENT_ENDPOINT_REQUEST_SIZE as usize);
    let Ok(body) = to_bytes(request.into_body(), buffer_limit).await else {
        return error("POST data too big").to_string().into_response();
    };
    if body.len() > StartupState::read(&state.startup).max_client_endpoint_request_size() {
        return error("POST data too big").to_string().into_response();
    }

    let mut fields = BTreeMap::new();
    for (name, value) in form_urlencoded::parse(&body) {
        fields.entry(name).or_insert(value);
    }

    let (value, line_ending) = match field(&fields, "method") {
        Some("initConnect") => {
            return init_connect(&fields, local_session, &state, admission_events).await;
        }
        Some("submitCard") => (
            submit_card(&fields, local_session, admission_events),
            "\r\n",
        ),
        Some("getEndpoints") => {
            let value = match field(&fields, "token") {
                Some(token) => match local_session {
                    Some((sessions, ConnectInfo(peer)))
                        if sessions.authorizes_http(peer.ip(), token) =>
                    {
                        configured_endpoints(&StartupState::read(&state.startup))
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
                    let filter = field(&fields, "resources");
                    let (service, base) = {
                        let custom = state.custom_resources.borrow();
                        let startup = StartupState::read(&state.startup);
                        let Some(service) = startup.escrow.clone() else {
                            let body = client_resources::configuration_body(
                                &state.file_server,
                                filter,
                                state.onesync.is_some(),
                                &custom,
                                &startup.file_servers,
                            );
                            return ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], body)
                                .into_response();
                        };
                        let document = client_resources::configuration(
                            &state.file_server,
                            filter,
                            state.onesync.is_some(),
                            &custom,
                            &startup.file_servers,
                        );
                        (
                            service,
                            serde_json::to_value(document)
                                .expect("serializable resource configuration"),
                        )
                    };
                    service
                        .configuration(peer, token, filter, base)
                        .await
                        .unwrap_or_else(|_| error("Cfx resource configuration unavailable."))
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

fn configured_endpoints(state: &StartupState) -> Value {
    let endpoints = String::from_utf8_lossy(state.client_endpoints());
    let whitespace = |character: char| matches!(character, '\u{0009}'..='\u{000d}' | ' ');
    let addresses = endpoints
        .starts_with(whitespace)
        .then_some("")
        .into_iter()
        .chain(
            endpoints
                .split(whitespace)
                .filter(|address| !address.is_empty()),
        )
        .chain(endpoints.ends_with(whitespace).then_some(""));
    Value::Array(
        addresses
            .map(|address| Value::String(address.into()))
            .collect(),
    )
}

fn submit_card(
    fields: &Fields<'_>,
    local_session: Option<(&Sessions, ConnectInfo<SocketAddr>)>,
    events: Option<mpsc::Sender<IncomingEvent>>,
) -> Value {
    let (Some(token), Some(data)) = (field(fields, "token"), field(fields, "data")) else {
        return error("fields missing");
    };
    let Some((sessions, ConnectInfo(peer))) = local_session else {
        return error("no client");
    };
    let Some(source) = sessions.card_source(peer.ip(), token) else {
        return if sessions.authorizes_http(peer.ip(), token) {
            json!({"result": "ok"})
        } else {
            error("no client")
        };
    };
    if let Some(events) = events
        && events
            .try_send(IncomingEvent::CardSubmission {
                source,
                data: data.to_owned(),
            })
            .is_ok()
    {
        json!({"result": "ok"})
    } else {
        error("The server is busy. Please retry.")
    }
}

async fn init_connect(
    fields: &Fields<'_>,
    local_session: Option<(&Sessions, ConnectInfo<SocketAddr>)>,
    state: &ClientState,
    events: Option<mpsc::Sender<IncomingEvent>>,
) -> Response {
    let admission = match parse_connection(fields, local_session, state).await {
        Ok(request) => request,
        Err(reason) => return connect_line(error(reason)).into_response(),
    };
    let reservation = match admission.sessions.reserve_connecting(
        admission.address.ip(),
        admission.guid,
        admission.name.clone(),
        admission.identity.clone(),
    ) {
        Ok(reservation) => reservation,
        Err(reason) => return connect_line(error(reason)).into_response(),
    };
    let check_join = {
        let settings = StartupState::read(&state.startup);
        console_bool(&settings.text_convar("txAdminServerMode"))
            && console_bool(&settings.text_convar("txAdmin-checkPlayerJoin"))
    };
    let panel = if check_join {
        let Some(panel) = state.txadmin.clone() else {
            return connect_line(error("[txAdmin] Player validation is unavailable."))
                .into_response();
        };
        Some(panel)
    } else {
        None
    };
    let (notices, receiver) = mpsc::channel(16);
    let finish = notices
        .clone()
        .try_reserve_owned()
        .expect("new admission channel");
    let deadline = Instant::now() + Duration::from_secs(if check_join { 270 } else { 120 });
    let request = ConnectionRequest {
        source: reservation.id,
        name: admission.name.clone(),
        notices,
        finish,
    };
    if let Some(panel) = panel {
        let identity = admission.identity.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                () = request.notices.closed() => return,
                result = panel.check_join(&request.name, &identity.identifiers, &identity.tokens, |message| {
                    let _ = request.notices.try_send(ConnectionNotice::Frame(
                        json!({"defer": true, "deferVersion": 2, "message": message}),
                    ));
                }) => result,
            };
            match result {
                Ok(()) => dispatch_connection(events, request),
                Err(reason) => {
                    request.finish.send(ConnectionNotice::Finished(Err(reason)));
                }
            }
        });
    } else {
        dispatch_connection(events, request);
    }
    let mut pending = PendingAdmission {
        admission,
        reservation,
        notices: receiver,
        deadline,
    };
    match pending.next(false).await {
        ConnectionNotice::Frame(frame) => {
            let frame = pending.frame(frame);
            let first = stream::once(async move { Ok::<_, Infallible>(frame) });
            let rest = stream::unfold(Some(pending), |pending| async {
                let mut pending = pending?;
                match pending.next(true).await {
                    ConnectionNotice::Frame(frame) => {
                        Some((Ok(pending.frame(frame)), Some(pending)))
                    }
                    ConnectionNotice::Finished(outcome) => Some((
                        Ok(connect_line(
                            pending
                                .admission
                                .complete(outcome, Some(&pending.reservation)),
                        )),
                        None,
                    )),
                }
            });
            Response::new(Body::from_stream(first.chain(rest)))
        }
        ConnectionNotice::Finished(outcome) => connect_line(
            pending
                .admission
                .complete(outcome, Some(&pending.reservation)),
        )
        .into_response(),
    }
}

fn dispatch_connection(events: Option<mpsc::Sender<IncomingEvent>>, request: ConnectionRequest) {
    let Some(events) = events else {
        request
            .finish
            .send(ConnectionNotice::Finished(Ok(Map::new())));
        return;
    };
    match events.try_reserve() {
        Ok(permit) => permit.send(IncomingEvent::Connecting(request)),
        Err(_) => {
            request.finish.send(ConnectionNotice::Finished(Err(
                "The server is busy. Please retry.".into(),
            )));
        }
    }
}

struct PendingAdmission {
    admission: Admission,
    reservation: ConnectingPlayerGuard,
    notices: mpsc::Receiver<ConnectionNotice>,
    deadline: Instant,
}

impl PendingAdmission {
    fn frame(&self, mut frame: Value) -> String {
        if frame.get("card").is_some() {
            frame["token"] = json!(self.reservation.card_token);
        }
        connect_line(frame)
    }

    async fn next(&mut self, deferred: bool) -> ConnectionNotice {
        tokio::select! {
            biased;
            () = sleep_until(self.deadline) =>
                ConnectionNotice::Finished(Err("Connection deferral timed out.".into())),
            notice = self.notices.recv() => notice.unwrap_or_else(||
                ConnectionNotice::Finished(Err("Connection deferral ended before completion.".into()))),
            () = sleep(Duration::from_secs(1)), if deferred =>
                ConnectionNotice::Frame(json!({"defer": true, "deferVersion": 2, "message": null})),
        }
    }
}

fn connect_line(value: Value) -> String {
    format!("{value}\r\n")
}

struct Admission {
    startup: SharedStartupState,
    cfx: Option<crate::escrow::Client>,
    identity: PlayerIdentity,
    sessions: Sessions,
    address: SocketAddr,
    guid: u64,
    name: String,
    game: String,
    onesync: Option<OneSyncSettings>,
    pure_level: i32,
    script_hook_allowed: bool,
    enhanced_host_support: bool,
}

async fn parse_connection(
    fields: &Fields<'_>,
    local_session: Option<(&Sessions, ConnectInfo<SocketAddr>)>,
    client: &ClientState,
) -> Result<Admission, String> {
    let (Some(name), Some(guid), Some(version)) = (
        field(fields, "name"),
        field(fields, "guid"),
        field(fields, "protocol"),
    ) else {
        return Err("fields missing".into());
    };
    if protocol(version) < 12 {
        return Err(concat!(
            "Client/server version mismatch. Restart your game client to update. ",
            "If that did not help, this server is using too new a version for the current game client."
        ).into());
    }
    let game = field(fields, "gameName").unwrap_or_default();
    let intended = StartupState::read(&client.startup).game_name();
    if game != intended && !(game.is_empty() && intended == "gta5") {
        return Err(format!("Client/Server game mismatch: {game}/{intended}"));
    }
    let Some((sessions, ConnectInfo(peer))) = local_session else {
        if intended == "rdr3" {
            return Err(SESSION_UNAVAILABLE.replace("FiveM", "RedM"));
        }
        return Err(SESSION_UNAVAILABLE.into());
    };
    let Ok(guid) = guid.parse::<u64>() else {
        return Err("Invalid client GUID.".into());
    };
    let name: String = name
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect();
    if name.trim().is_empty() {
        return Err("Parsing name failed.".into());
    }

    let service = StartupState::read(&client.startup).escrow.clone();
    let mut cfx = if let Some(service) = service {
        Some(
            service
                .admit(peer, json!(fields))
                .await
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let state = StartupState::read(&client.startup);
    let onesync = client.onesync;
    let (mut identifiers, tokens) = if let Some(verified) = &mut cfx {
        (
            std::mem::take(&mut verified.identifiers),
            std::mem::take(&mut verified.tokens),
        )
    } else if peer.ip().to_canonical().is_loopback() && state.convar(b"sv_lan") == Some(b"true") {
        (Vec::new(), Vec::new())
    } else {
        let ticket =
            field(fields, "cfxTicket2").ok_or("No authentication ticket was specified.")?;
        client
            .verifier
            .as_ref()
            .ok_or("Signed Cfx.re admission is unavailable on this server.")?
            .verify(ticket, guid, intended)?
    };
    if !identifiers.iter().any(|id| id.starts_with("ip:")) {
        identifiers.push(format!("ip:{}", peer.ip().to_canonical()));
    }
    let providers: Vec<_> = identifiers
        .iter()
        .filter_map(|id| id.split_once(':').map(|(kind, _)| kind))
        .collect();
    check_provider_policy(&state, &providers)?;
    if let Some(reason) = state.temporary_ban_reason(&identifiers, std::time::Instant::now()) {
        return Err(format!(
            "You are temporarily banned from this server. {reason}"
        ));
    }
    Ok(Admission {
        startup: client.startup.clone(),
        cfx,
        identity: PlayerIdentity {
            commerce: Default::default(),
            identifiers: identifiers.into(),
            tokens: tokens.into(),
        },
        script_hook_allowed: state.convar(b"sv_scripthookallowed") == Some(b"true"),
        pure_level: state
            .convar(b"sv_purelevel")
            .and_then(crate::config::console_decimal)
            .unwrap_or_default(),
        enhanced_host_support: onesync.is_none()
            && state.convar(b"sv_enhancedhostsupport") == Some(b"true"),
        sessions: sessions.clone(),
        address: peer,
        guid,
        name,
        game: game.to_owned(),
        onesync,
    })
}

fn check_provider_policy(state: &StartupState, verified_providers: &[&str]) -> Result<(), String> {
    if state.convar(b"sv_enforcesteamauth") == Some(b"true")
        && !verified_providers.contains(&"steam")
    {
        return Err("No linked Steam account was found while this server requires one. Please try restarting your game.".into());
    }

    let (min_trust, max_variance) = state.auth_thresholds();
    let (trust, variance) = verified_providers
        .iter()
        .filter_map(|provider| match *provider {
            "ip" => Some((5, 5)),
            "license" | "steam" => Some((5, 1)),
            _ => None,
        })
        .fold(
            (i32::MIN, i32::MAX),
            |(trust, variance), (other_trust, other_variance)| {
                (trust.max(other_trust), variance.min(other_variance))
            },
        );
    if trust < min_trust || variance > max_variance {
        return Err("You can not join this server due to your identifiers being insufficient. Please try starting Steam or another identity provider and try again.".into());
    }
    Ok(())
}

impl Admission {
    fn complete(
        mut self,
        outcome: Result<Map<String, Value>, String>,
        reservation: Option<&ConnectingPlayerGuard>,
    ) -> Value {
        let handover = match outcome {
            Ok(handover) => handover,
            Err(reason) => return error(reason),
        };
        if let Some(reason) = StartupState::read(&self.startup)
            .temporary_ban_reason(&self.identity.identifiers, std::time::Instant::now())
        {
            return error(format!(
                "You are temporarily banned from this server. {reason}"
            ));
        }
        let cfx_reply = self.cfx.as_mut().map(|client| client.response.take());
        match self.sessions.admit_with_source(
            self.address.ip(),
            self.guid,
            self.name,
            self.identity,
            reservation,
            self.cfx,
        ) {
            Ok(token) => {
                if let Some(mut response) = cfx_reply {
                    if let Some(data) = response["handover"].as_object_mut() {
                        data.extend(handover);
                    } else {
                        response["handover"] = Value::Object(handover);
                    }
                    return response;
                }
                json!({
                    "protocol": 5,
                    "bitVersion": 0x202501010000_u64,
                    "pure": self.pure_level,
                    "sH": self.script_hook_allowed,
                    "enhancedHostSupport": self.enhanced_host_support,
                    "onesync": self.onesync.is_some(),
                    "onesync_big": self.onesync.is_some_and(|settings| settings.big),
                    "onesync_lh": self.onesync.is_some_and(|settings| settings.extended_ids),
                    "onesync_population": self.onesync.is_some_and(|settings| settings.population),
                    "token": token,
                    "gamename": self.game,
                    "netlibVersion": 2,
                    "maxClients": self.sessions.capacity(),
                    "handover": handover,
                })
            }
            Err(reason) => error(reason),
        }
    }
}

async fn download(
    State(state): State<Arc<ClientState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((resource, file)): Path<(String, String)>,
    request: Request,
) -> Response {
    let Some(token) = request
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if request.headers().contains_key(header::ORIGIN)
        || !state
            .sessions
            .as_ref()
            .is_some_and(|s| s.authorizes_http(peer.ip(), token))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if file != "resource.rpf" {
        let startup = StartupState::read(&state.startup);
        let host = peer.ip().to_canonical();
        if startup.file_server_proxy_only() && !startup.is_status_proxy(host) {
            return (
                StatusCode::FORBIDDEN,
                format!("Host {host} is not allowed to access this endpoint."),
            )
                .into_response();
        }
    }
    let service = StartupState::read(&state.startup).escrow.clone();
    if let Some(service) = service.filter(|s| s.contains(&resource)) {
        return match service.download(peer, token, &resource, &file).await {
            Ok(bytes) => bytes.into_response(),
            Err(_) => StatusCode::FORBIDDEN.into_response(),
        };
    }
    let resources = state.custom_resources.borrow();
    match client_resources::download(&resource, &file, &resources) {
        Some(content) => content.serve(request.headers(), resources.file_hash(&resource, &file)),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;

    #[test]
    fn scores_only_recognized_verified_providers() {
        let state = StartupState::new(&ServerConfig::default());
        let mut state = StartupState::write(&state);
        assert!(check_provider_policy(&state, &[]).is_err());
        assert!(check_provider_policy(&state, &["fivem", "discord"]).is_err());
        assert!(check_provider_policy(&state, &["ip"]).is_ok());

        state.set_convar(b"sv_authMinTrust", b"5");
        state.set_convar(b"sv_authMaxVariance", b"1");
        assert!(check_provider_policy(&state, &["ip", "fivem"]).is_err());
        assert!(check_provider_policy(&state, &["ip", "license"]).is_ok());
        assert!(check_provider_policy(&state, &["ip", "steam"]).is_ok());

        state.set_convar(b"sv_enforceSteamAuth", b"true");
        assert!(check_provider_policy(&state, &["ip", "license"]).is_err());
        assert!(check_provider_policy(&state, &["ip", "license", "steam"]).is_ok());
    }
}
