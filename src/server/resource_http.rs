pub(super) mod header_case;

use std::{
    collections::HashMap,
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant},
};

use super::event_limits::{Bucket, Limit};
use crate::config::StartupState;
use axum::{
    body::{Body, Bytes, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use tokio::sync::{mpsc, oneshot};

#[derive(Default)]
pub(crate) struct RequestLimits(HashMap<String, HashMap<IpAddr, Peer>>);

struct Peer {
    bucket: Bucket,
    updated: Instant,
    overflow: bool,
    blocked_until: Option<Instant>,
}

impl RequestLimits {
    pub(crate) fn remove(&mut self, resource: &str) {
        self.0.remove(resource);
    }

    pub(crate) fn allow(
        &mut self,
        resource: &str,
        address: IpAddr,
        state: &StartupState,
        now: Instant,
    ) -> bool {
        let address = address.to_canonical();
        if state.is_status_proxy(address) {
            return true;
        }
        let defaults = Limit {
            rate: 10.0,
            burst: 25.0,
        };
        let mut limit = defaults.with_convars(
            state,
            format!("ratelimiter_http_{resource}_rate").as_bytes(),
            format!("ratelimiter_http_{resource}_burst").as_bytes(),
        );
        if limit.rate <= 0.01 || limit.burst <= 0.01 {
            limit = defaults;
        }
        let peers = self.0.entry(resource.to_owned()).or_default();
        if peers.len() >= 4000
            && !peers.contains_key(&address)
            && let Some((&oldest, _)) = peers.iter().min_by_key(|(_, p)| p.updated)
        {
            peers.remove(&oldest);
        }
        let peer = peers.entry(address).or_insert_with(|| Peer {
            bucket: Bucket::default(),
            updated: now,
            overflow: false,
            blocked_until: None,
        });
        if peer.blocked_until.is_some_and(|until| now < until) {
            return false;
        }
        peer.updated = now;
        let overflow = Limit {
            rate: limit.rate * 1.5,
            burst: limit.burst * 1.5,
        };
        if peer
            .bucket
            .consume(if peer.overflow { overflow } else { limit }, 1.0, now)
        {
            return true;
        }
        peer.overflow = true;
        peer.bucket = Bucket::default();
        if !peer.bucket.consume(overflow, 1.0, now) {
            peer.blocked_until = Some(now + Duration::from_secs(15));
        }
        false
    }
}

const BODY_LIMIT: usize = 8 * 1024 * 1024;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

struct ReadBody(tokio::task::JoinHandle<()>);

impl Drop for ReadBody {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) struct Request {
    pub(crate) resource: String,
    pub(crate) path: String,
    pub(crate) address: SocketAddr,
    pub(crate) method: String,
    pub(crate) headers: Vec<(String, axum::http::HeaderValue)>,
    pub(crate) body: oneshot::Receiver<Option<Bytes>>,
    pub(crate) head: oneshot::Sender<Option<(StatusCode, HeaderMap)>>,
    pub(crate) chunks: mpsc::UnboundedSender<Bytes>,
}

pub(super) async fn handle(parts: &Parts, body: Body) -> Option<Response> {
    let path = parts.uri.path().strip_prefix('/')?;
    let (resource, local) = match path.split_once('/') {
        Some((resource, _)) => (
            resource,
            &parts.uri.path_and_query()?.as_str()[resource.len() + 1..],
        ),
        None if parts.uri.query().is_none() => (path, "/"),
        None => return None,
    };
    if resource.is_empty() {
        return None;
    }
    dispatch(parts, body, resource, local).await
}

pub(super) async fn monitor(request: axum::extract::Request) -> Response {
    let (parts, body) = request.into_parts();
    let target = parts.uri.path_and_query().map_or("/", |path| path.as_str());
    dispatch(&parts, body, "monitor", target)
        .await
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

async fn dispatch(parts: &Parts, body: Body, resource: &str, path: &str) -> Option<Response> {
    let sender = &parts
        .extensions
        .get::<std::sync::Arc<super::HttpEndpoint>>()?
        .resources;
    let ConnectInfo(address) = *parts.extensions.get::<ConnectInfo<SocketAddr>>()?;
    let (body_sender, input) = oneshot::channel();
    let (head, output) = oneshot::channel();
    let (chunks, stream) = mpsc::unbounded_channel();
    let request = Request {
        resource: resource.to_owned(),
        path: path.to_owned(),
        address,
        method: parts.method.as_str().to_owned(),
        headers: header_case::script_headers(parts),
        body: input,
        head,
        chunks,
    };
    if sender.try_send(request).is_err() {
        return Some(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let reader = ReadBody(tokio::spawn(async move {
        let body = to_bytes(body, BODY_LIMIT);
        let result = tokio::time::timeout(RESPONSE_TIMEOUT, body).await;
        let _ = body_sender.send(result.ok().and_then(Result::ok));
    }));
    match tokio::time::timeout(RESPONSE_TIMEOUT, output).await {
        Ok(Ok(Some((status, headers)))) => {
            let body =
                futures_util::stream::unfold((stream, reader), |(mut stream, reader)| async {
                    stream
                        .recv()
                        .await
                        .map(|chunk| (Ok::<_, Infallible>(chunk), (stream, reader)))
                });
            let mut response = (status, Body::from_stream(body)).into_response();
            *response.headers_mut() = headers;
            Some(response)
        }
        Ok(Ok(None)) => None,
        Ok(Err(_)) => Some(StatusCode::SERVICE_UNAVAILABLE.into_response()),
        Err(_) => Some(StatusCode::GATEWAY_TIMEOUT.into_response()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "release performance probe"]
    fn profile_peer_eviction_resource_http() {
        use crate::metrics::peer_eviction_probe::{Probe, address};

        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut limits = RequestLimits::default();
        let mut probe = Probe::new();
        for (ip, now) in probe.requests() {
            let state = StartupState::read(&state);
            let start = Instant::now();
            if probe.ordered
                && let Some(peers) = limits.0.get_mut("probe")
            {
                probe.prepare(peers, ip, |peer| peer.updated);
            }
            let allowed = limits.allow("probe", ip, &state, now);
            probe.record(ip, now);
            let elapsed = start.elapsed();
            drop(state);
            assert!(allowed);
            probe.measure(elapsed);
        }
        probe.verify("resource_http", &limits.0["probe"]);
        let state = StartupState::read(&state);
        let now = limits.0["probe"][&address(0)].updated;
        for i in 0..24 {
            assert_eq!(limits.allow("probe", address(0), &state, now), i < 23);
        }
    }

    #[test]
    fn limits_script_http_by_resource_and_address_with_proxy_exemption() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut state = StartupState::write(&state);
        state.set_convar(b"sv_proxyIPRanges", b"");
        state.set_convar(b"rateLimiter_http_probe_burst", b"3");
        state.set_convar(b"rateLimiter_http_probe_rate", b"1");
        let peer = IpAddr::from([127, 0, 0, 1]);
        let now = Instant::now();
        let mut limits = RequestLimits::default();
        for expected in [true, true, true, false, true, true] {
            assert_eq!(limits.allow("probe", peer, &state, now), expected);
        }
        assert!(limits.allow("probe", IpAddr::from([127, 0, 0, 2]), &state, now));
        assert!(limits.allow("other", peer, &state, now));
        let later = now + Duration::from_millis(1150);
        for expected in [true, true, true, false] {
            assert_eq!(limits.allow("probe", peer, &state, later), expected);
        }
        state.set_convar(b"sv_proxyIPRanges", b"127.0.0.1/32");
        for _ in 0..40 {
            assert!(limits.allow("probe", peer, &state, later));
        }
    }
}
