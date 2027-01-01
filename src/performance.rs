use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, LazyLock},
};

use axum::{
    extract::ConnectInfo,
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::watch;

use crate::{
    config::{SharedStartupState, StartupState},
    metrics::{CloseConnection, Decision, Metrics},
};

const PAGE_PATH: &str = "/rustperf";
const DATA_PATH: &str = "/rustperf/data";

static PAGE: LazyLock<String> =
    LazyLock::new(|| include_str!("performance.html").replace("\r\n", "\n"));

static POLICY: LazyLock<String> = LazyLock::new(|| {
    let hash = |tag: &str| {
        let (_, rest) = PAGE.split_once(&format!("<{tag}>")).expect("inline block");
        let (block, _) = rest.split_once(&format!("</{tag}>")).expect("closed block");
        STANDARD.encode(Sha256::digest(block))
    };
    format!(
        "default-src 'none'; script-src 'sha256-{}'; style-src 'sha256-{}'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        hash("script"),
        hash("style")
    )
});

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) uptime_seconds: u64,
    pub(crate) measured_seconds: u64,
    pub(crate) players: usize,
    pub(crate) server: Usage,
    pub(crate) loops: Vec<LoopRow>,
    pub(crate) hitches: u64,
    pub(crate) last_hitch: Option<String>,
    pub(crate) resources: Vec<ResourceRow>,
    pub(crate) processes: Vec<ProcessRow>,
    pub(crate) events: Vec<EventRow>,
}

#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct Usage {
    pub(crate) cpu: Option<f64>,
    pub(crate) memory: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct LoopRow {
    pub(crate) name: &'static str,
    pub(crate) average: Option<f64>,
    pub(crate) longest: Option<f64>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResourceRow {
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) cpu: f64,
    pub(crate) longest: f64,
    pub(crate) memory: u64,
    pub(crate) process: Option<Usage>,
    pub(crate) bytes_in: f64,
    pub(crate) events_in: f64,
    pub(crate) bytes_out: f64,
    pub(crate) events_out: f64,
}

#[derive(Serialize)]
pub(crate) struct ProcessRow {
    pub(crate) name: &'static str,
    pub(crate) resources: Vec<String>,
    pub(crate) usage: Usage,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventRow {
    pub(crate) name: Option<String>,
    pub(crate) cpu: f64,
    pub(crate) calls: u64,
    pub(crate) calls_per_second: f64,
    pub(crate) longest: f64,
    pub(crate) sent: u64,
    pub(crate) sent_per_second: f64,
    pub(crate) bytes_in: u64,
    pub(crate) bytes_out: u64,
    pub(crate) resource: Option<String>,
}

#[derive(Clone)]
struct Live {
    token: Arc<str>,
    snapshot: Arc<Snapshot>,
}

pub(crate) struct Page {
    live: watch::Sender<Option<Live>>,
    failures: Metrics,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            live: watch::channel(None).0,
            failures: Metrics::default(),
        }
    }
}

impl Page {
    pub(crate) fn open(&self) -> Result<(), getrandom::Error> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        let token = secret.iter().map(|byte| format!("{byte:02x}"));
        self.live.send_replace(Some(Live {
            token: token.collect::<String>().into(),
            snapshot: Arc::default(),
        }));
        Ok(())
    }

    pub(crate) fn close(&self) {
        self.live.send_replace(None);
    }

    pub(crate) fn publish(&self, snapshot: Snapshot) {
        let snapshot = Arc::new(snapshot);
        self.live.send_modify(|live| {
            if let Some(live) = live {
                live.snapshot = snapshot;
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Option<Arc<Snapshot>> {
        let live = self.live.borrow();
        live.as_ref().map(|live| Arc::clone(&live.snapshot))
    }

    pub(crate) fn address(&self) -> Option<String> {
        let live = self.live.borrow();
        live.as_ref()
            .map(|live| format!("{PAGE_PATH}#{}", live.token))
    }

    fn data(&self, live: &Live, headers: &HeaderMap, peer: Option<IpAddr>) -> Response {
        let accepted = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
            .is_some_and(|token| bool::from(token.ct_eq(live.token.as_bytes())));
        if accepted {
            let body = serde_json::to_vec(&*live.snapshot).expect("performance data is plain JSON");
            return ([(header::CONTENT_TYPE, "application/json")], body).into_response();
        }
        match peer.map_or(Decision::Allow, |peer| self.failures.check_peer(peer)) {
            Decision::Allow => (StatusCode::UNAUTHORIZED, "Unauthorized.").into_response(),
            Decision::Reject => {
                (StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded.").into_response()
            }
            Decision::Close => (
                axum::Extension(CloseConnection),
                StatusCode::TOO_MANY_REQUESTS,
            )
                .into_response(),
        }
    }
}

pub(crate) fn serve(state: &SharedStartupState, parts: &Parts) -> Option<Response> {
    let path = parts.uri.path();
    if parts.method != Method::GET || !matches!(path, PAGE_PATH | DATA_PATH) {
        return None;
    }
    let page = Arc::clone(&StartupState::read(state).performance);
    let live = page.live.borrow().clone()?;
    let content = if path == PAGE_PATH {
        (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            PAGE.as_str(),
        )
            .into_response()
    } else {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        page.data(&live, &parts.headers, peer.map(|peer| peer.0.ip()))
    };
    let protection = [
        (header::CONTENT_SECURITY_POLICY, POLICY.as_str()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ];
    Some((protection, content).into_response())
}
