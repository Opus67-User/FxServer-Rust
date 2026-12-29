mod ticket;

use std::{
    borrow::Cow,
    collections::BTreeMap,
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes, HttpBody, to_bytes},
    extract::{ConnectInfo, Path, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::any,
};
use futures_util::{StreamExt, stream};
use serde_json::{Map, Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep},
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

const REPLACE_TIMEOUT: Duration = Duration::from_secs(5);
const SEND_PIECE_BYTES: usize = 1024 * 1024;
const TOKEN_HEADER: &str = "x-citizenfx-token";
const REAL_IP_HEADER: &str = "x-real-ip";
const FORWARDED_FOR_HEADER: &str = "x-forwarded-for";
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

#[derive(Clone, Copy)]
struct LocalSession<'a> {
    sessions: &'a Sessions,
    peer: SocketAddr,
    client: SocketAddr,
}

fn client_address(peer: SocketAddr, headers: &HeaderMap, state: &StartupState) -> SocketAddr {
    let mut client = peer.ip().to_canonical();
    if state.is_status_proxy(client) {
        let parse = |value: &str| {
            value
                .trim()
                .parse::<IpAddr>()
                .ok()
                .map(|ip| ip.to_canonical())
        };
        if let Some(ip) = headers
            .get(REAL_IP_HEADER)
            .and_then(|value| parse(value.to_str().ok()?))
        {
            client = ip;
        } else {
            let hops: Vec<_> = headers
                .get_all(FORWARDED_FOR_HEADER)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(','))
                .collect();
            for ip in hops.into_iter().rev().map_while(parse) {
                client = ip;
                if !state.is_status_proxy(ip) {
                    break;
                }
            }
        }
    }
    SocketAddr::new(client, peer.port())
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
        .route("/files", any(files))
        .route("/files/", any(files))
        .route("/files/{*path}", any(files))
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
    let local_session = state
        .sessions
        .as_ref()
        .zip(peer)
        .map(|(sessions, ConnectInfo(peer))| LocalSession {
            sessions,
            peer,
            client: client_address(peer, request.headers(), &StartupState::read(&state.startup)),
        })
        .filter(|session| {
            session.sessions.allows_peer(session.peer.ip())
                && session.sessions.allows_peer(session.client.ip())
                && !request.headers().contains_key(header::ORIGIN)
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
                    Some(LocalSession { sessions, peer, .. })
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
                (
                    Some(LocalSession {
                        sessions,
                        peer,
                        client,
                    }),
                    Some(token),
                ) if sessions.authorizes_http(peer.ip(), token) => {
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
                        .configuration(client, token, filter, base)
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
    local_session: Option<LocalSession<'_>>,
    events: Option<mpsc::Sender<IncomingEvent>>,
) -> Value {
    let (Some(token), Some(data)) = (field(fields, "token"), field(fields, "data")) else {
        return error("fields missing");
    };
    let Some(LocalSession { sessions, peer, .. }) = local_session else {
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
    local_session: Option<LocalSession<'_>>,
    state: &ClientState,
    events: Option<mpsc::Sender<IncomingEvent>>,
) -> Response {
    let admission = match parse_connection(fields, local_session, state).await {
        Ok(request) => request,
        Err(reason) => return connect_line(error(reason)).into_response(),
    };
    drop_previous_session(&admission.sessions, admission.guid).await;
    let reservation = match admission.sessions.reserve_connecting(
        admission.address.ip(),
        admission.proxied,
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

async fn drop_previous_session(sessions: &Sessions, guid: u64) {
    sessions.replace(guid);
    let deadline = Instant::now() + REPLACE_TIMEOUT;
    while sessions.has_guid(guid) && Instant::now() < deadline {
        sleep(Duration::from_millis(5)).await;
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
    proxied: bool,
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
    local_session: Option<LocalSession<'_>>,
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
    let Some(LocalSession {
        sessions,
        peer,
        client: address,
    }) = local_session
    else {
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
                .admit(address, json!(fields))
                .await
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let proxied = sessions.trusts_proxy(peer.ip());
    let state = StartupState::read(&client.startup);
    let onesync = client.onesync;
    let (mut identifiers, tokens) = if let Some(verified) = &mut cfx {
        (
            std::mem::take(&mut verified.identifiers),
            std::mem::take(&mut verified.tokens),
        )
    } else if peer.ip().to_canonical().is_loopback()
        && address.ip().is_loopback()
        && state.convar(b"sv_lan") == Some(b"true")
    {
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
        identifiers.push(format!("ip:{}", address.ip()));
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
        address,
        proxied,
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

fn invalid_client() -> Response {
    (
        StatusCode::FORBIDDEN,
        Body::from("Filter failed: Not a valid client.."),
    )
        .into_response()
}

async fn files(
    state: State<Arc<ClientState>>,
    peer: ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    if request.method() != Method::GET {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            Body::from("/files is GET only"),
        )
            .into_response();
    }
    let path = request.uri().path().strip_prefix("/files/");
    let Some((resource, file)) = path.and_then(|path| path.split_once('/')) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let resource = resource.to_owned();
    let file = file.rsplit('/').next().unwrap_or_default();
    let file = percent_encoding::percent_decode_str(file)
        .decode_utf8_lossy()
        .into_owned();
    download(state, peer, Path((resource, file)), request).await
}

fn missing_file(state: &ClientState, resource: &str, file: &str) -> Option<Response> {
    let startup = StartupState::read(&state.startup);
    if startup
        .escrow
        .as_ref()
        .is_some_and(|s| s.contains(resource))
    {
        return None;
    }
    let resources = state.custom_resources.borrow();
    let onesync = state.onesync.is_some();
    let found = |file| client_resources::download_with_hash(resource, file, onesync, &resources);
    if found(file).is_some() {
        return None;
    }
    let missing = if found("resource.rpf").is_some() {
        format!("file: {resource}/{file}")
    } else {
        format!("resource: {resource}")
    };
    let message = format!("Not found. (missing requested {missing})");
    Some((StatusCode::NOT_FOUND, Body::from(message)).into_response())
}

async fn download(
    State(state): State<Arc<ClientState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((resource, file)): Path<(String, String)>,
    request: Request,
) -> Response {
    if let Some(response) = missing_file(&state, &resource, &file) {
        return response;
    }
    let Some((token, sessions)) = request
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .zip(state.sessions.as_ref())
    else {
        return invalid_client();
    };
    if request.headers().contains_key(header::ORIGIN) || !sessions.authorizes_http(peer.ip(), token)
    {
        return invalid_client();
    }
    let sending = {
        let (sessions, token) = (sessions.clone(), token.to_owned());
        move || {
            sessions.authorizes_http(peer.ip(), &token);
        }
    };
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
        let client = client_address(peer, request.headers(), &StartupState::read(&state.startup));
        return match service.download(client, token, &resource, &file).await {
            Ok(bytes) => send_in_pieces(bytes.into_response(), sending),
            Err(_) => StatusCode::FORBIDDEN.into_response(),
        };
    }
    let found = client_resources::download_with_hash(
        &resource,
        &file,
        state.onesync.is_some(),
        &state.custom_resources.borrow(),
    )
    .map(|(asset, hash)| (asset, hash.map(str::to_owned)));
    let Some((asset, hash)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match asset.open(&file).await {
        Ok(content) => send_in_pieces(content.serve(request.headers(), hash.as_deref()), sending),
        Err(error) => {
            crate::console::error!("Could not send {resource}/{file} to a player: {error:#}");
            state.custom_resources.borrow().report_changed(&resource);
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

fn send_in_pieces(mut response: Response, on_piece: impl Fn() + Send + 'static) -> Response {
    if let Some(length) = response.body().size_hint().exact() {
        response
            .headers_mut()
            .entry(header::CONTENT_LENGTH)
            .or_insert_with(|| length.into());
    }
    response.map(|body| {
        let state = (body.into_data_stream(), Bytes::new(), on_piece);
        Body::from_stream(stream::unfold(
            state,
            async |(mut source, mut rest, on_piece)| {
                if rest.is_empty() {
                    rest = match source.next().await? {
                        Ok(bytes) => bytes,
                        Err(error) => return Some((Err(error), (source, rest, on_piece))),
                    };
                }
                on_piece();
                let piece = rest.split_to(rest.len().min(SEND_PIECE_BYTES));
                Some((Ok(piece), (source, rest, on_piece)))
            },
        ))
    })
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

    const PROXY: &str = "127.0.0.1:41000";

    fn client_state(online: bool) -> Arc<ClientState> {
        let startup = StartupState::new(&ServerConfig::default());
        StartupState::write(&startup).set_convar(b"sv_proxyIPRanges", b"127.0.0.1/32");
        Arc::new(ClientState {
            verifier: None,
            sessions: Some(
                Sessions::new(2)
                    .with_online(online)
                    .with_proxies(startup.clone()),
            ),
            file_server: String::new(),
            onesync: Some(OneSyncSettings::default()),
            custom_resources: watch::channel(Default::default()).1,
            startup,
            txadmin: None,
        })
    }

    async fn post(state: &Arc<ClientState>, peer: &str, real_ip: &str, form: &str) -> Value {
        let mut request = Request::post("/client")
            .header(REAL_IP_HEADER, real_ip)
            .body(Body::from(form.to_owned()))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        let response = handle(State(state.clone()), request).await;
        let body = to_bytes(response.into_body(), 65_536).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[test]
    fn forwarded_addresses_are_used_only_from_configured_proxies() {
        let state = client_state(true);
        let settings = StartupState::read(&state.startup);
        let resolve = |peer: &str, headers: &[(&'static str, &str)]| {
            let headers = headers
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect();
            client_address(peer.parse().unwrap(), &headers, &settings).to_string()
        };
        let real = (REAL_IP_HEADER, "192.0.2.7");
        assert_eq!(resolve(PROXY, &[real]), "192.0.2.7:41000");
        assert_eq!(
            resolve("[::ffff:127.0.0.1]:41000", &[real]),
            "192.0.2.7:41000"
        );
        assert_eq!(resolve("192.0.2.1:41000", &[real]), "192.0.2.1:41000");
        assert_eq!(resolve(PROXY, &[]), PROXY);
        assert_eq!(resolve(PROXY, &[(REAL_IP_HEADER, "invalid")]), PROXY);
        for (value, expected) in [
            ("203.0.113.9, 192.0.2.8", "192.0.2.8:41000"),
            ("203.0.113.9, 192.0.2.8, 127.0.0.1", "192.0.2.8:41000"),
            ("192.0.2.8, invalid", PROXY),
        ] {
            assert_eq!(resolve(PROXY, &[(FORWARDED_FOR_HEADER, value)]), expected);
        }
    }

    #[tokio::test]
    async fn proxied_clients_keep_their_session_across_requests_and_downloads() {
        let state = client_state(true);
        let sessions = state.sessions.as_ref().unwrap();
        let token = sessions
            .admit("192.0.2.7".parse().unwrap(), 42, "Remote".into())
            .unwrap();
        let form = format!("method=getEndpoints&token={token}");
        assert_eq!(post(&state, PROXY, "192.0.2.7", &form).await, json!([]));
        assert_eq!(
            post(&state, "192.0.2.8:41000", "192.0.2.7", &form).await,
            json!(false)
        );

        for (peer, expected) in [
            (PROXY, StatusCode::OK),
            ("192.0.2.7:41000", StatusCode::OK),
            ("192.0.2.8:41000", StatusCode::FORBIDDEN),
        ] {
            let request = Request::get("/files/rust_client/resource.rpf")
                .header(TOKEN_HEADER, &token)
                .body(Body::empty())
                .unwrap();
            let response = download(
                State(state.clone()),
                ConnectInfo(peer.parse().unwrap()),
                Path(("rust_client".into(), "resource.rpf".into())),
                request,
            )
            .await;
            assert_eq!(response.status(), expected, "{peer}");
        }
    }

    #[tokio::test]
    async fn lan_admission_never_covers_a_forwarded_remote_client() {
        let form = "method=initConnect&name=Test&guid=42&protocol=12&gameName=gta5";
        let state = client_state(true);
        StartupState::write(&state.startup).set_convar(b"sv_lan", b"true");
        assert_eq!(
            post(&state, PROXY, "192.0.2.7", form).await["error"],
            "No authentication ticket was specified."
        );
        assert!(post(&state, PROXY, "127.0.0.1", form).await["token"].is_string());
        StartupState::write(&state.startup).set_convar(b"sv_proxyIPRanges", b"192.0.2.0/24");
        assert_eq!(
            post(&state, "192.0.2.7:41000", "127.0.0.1", form).await["error"],
            "No authentication ticket was specified."
        );
        let offline = client_state(false);
        assert_eq!(
            post(&offline, PROXY, "192.0.2.7", form).await["error"],
            SESSION_UNAVAILABLE
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_queue_may_defer_a_player_for_twenty_minutes() {
        let state = client_state(true);
        StartupState::write(&state.startup).set_convar(b"sv_lan", b"true");
        StartupState::write(&state.startup).set_convar(b"sv_proxyIPRanges", b"");
        let (incoming, mut events) = mpsc::channel(1);
        let mut request = Request::post("/client")
            .body(Body::from(
                "method=initConnect&name=Test&guid=42&protocol=12&gameName=gta5",
            ))
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(
            "127.0.0.1:41000".parse::<SocketAddr>().unwrap(),
        ));
        request
            .extensions_mut()
            .insert(Arc::new(super::super::HttpEndpoint {
                incoming,
                resources: mpsc::channel(1).0,
                body_ready: Arc::default(),
                state: state.startup.clone(),
            }));
        let started = Instant::now();
        let queue = tokio::spawn(async move {
            let Some(IncomingEvent::Connecting(request)) = events.recv().await else {
                panic!("missing connection request");
            };
            for second in 0..1200 {
                if request.notices.is_closed() {
                    return;
                }
                let _ = request.notices.try_send(ConnectionNotice::Frame(
                    json!({"defer": true, "deferVersion": 2, "message": format!("Queue {second}")}),
                ));
                sleep(Duration::from_secs(1)).await;
            }
            request
                .finish
                .send(ConnectionNotice::Finished(Ok(Map::new())));
        });
        let response = handle(State(state.clone()), request).await;
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        let last = text.trim_end().lines().last().unwrap();
        assert!(
            last.contains("token"),
            "after {:?}: {last}",
            started.elapsed()
        );
        queue.await.unwrap();
    }

    #[tokio::test]
    async fn a_large_file_is_sent_in_pieces_that_keep_the_session() {
        let bytes: Vec<u8> = (0..SEND_PIECE_BYTES * 2 + 5).map(|i| i as u8).collect();
        let pieces = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sent = pieces.clone();
        let response = send_in_pieces(bytes.clone().into_response(), move || {
            sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let length = response.headers()[header::CONTENT_LENGTH].to_str().unwrap();
        assert_eq!(length, bytes.len().to_string());
        let received = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert!(received == bytes);
        assert_eq!(pieces.load(std::sync::atomic::Ordering::Relaxed), 3);
    }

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
