pub(crate) mod notices;

use std::{fmt, time::Duration};

use curl::easy::{Easy, IpResolve};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use super::IncomingEvent;
use crate::config::{SharedStartupState, StartupState};

const REGISTER_URL: &str = "https://cfx.re/api/register/?v=2";
const NOTICES_URL: &str = "https://gss.cfx-services.net/v1/public/promotions-targeting";
const MAX_BODY_BYTES: usize = 100 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_secs(15);
const BACKOFF_THRESHOLD: Duration = Duration::from_secs(15 * 60);
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);

pub(super) struct Registration {
    nucleus_token: String,
    register_url: String,
    notices_url: String,
}

#[derive(Deserialize)]
struct Registered {
    host: String,
}

impl Registration {
    pub(super) fn configured(state: &SharedStartupState, listed: bool) -> Option<Self> {
        if let Some(service) = &StartupState::read(state).escrow {
            let token = service.public_info.get("sv_licenseKeyToken")?.clone();
            if let Some(registration) = Self::with_credentials(token, service.nucleus_token.clone())
            {
                return Some(registration);
            }
            if !listed {
                return None;
            }
        }
        Self::with_credentials(
            std::env::var("CFX_LICENSE_KEY_TOKEN").ok()?,
            std::env::var("CFX_NUCLEUS_TOKEN").ok()?,
        )
    }

    fn with_credentials(license_key_token: String, nucleus_token: String) -> Option<Self> {
        if license_key_token.is_empty() || nucleus_token.is_empty() {
            return None;
        }
        Some(Self {
            nucleus_token,
            register_url: REGISTER_URL.to_owned(),
            notices_url: NOTICES_URL.to_owned(),
        })
    }

    pub(super) async fn run(
        self,
        port: u16,
        state: SharedStartupState,
        events: mpsc::Sender<IncomingEvent>,
    ) {
        let host = tokio::select! {
            host = self.register(port, &state) => host,
            () = events.closed() => return,
        };
        if events
            .send(IncomingEvent::NucleusConnected(host))
            .await
            .is_ok()
        {
            Self::fetch_notices(self.notices_url, events).await;
        }
    }

    pub(super) async fn renew(self, state: &SharedStartupState) {
        let Some(port) = StartupState::read(state).primary_tcp_port else {
            return;
        };
        let state = state.clone();
        let renewal = tokio::spawn(async move { self.register(port, &state).await });
        let _ = tokio::time::timeout(REQUEST_TIMEOUT, renewal).await;
    }

    async fn register(&self, port: u16, state: &SharedStartupState) -> String {
        let mut delay = RETRY_DELAY;
        loop {
            let url = self.register_url.clone();
            let ip = StartupState::read(state).text_convar("sv_listingIpOverride");
            let payload = json!({
                "token": self.nucleus_token,
                "port": port.to_string(),
                "ipOverride": ip,
            });
            let reply =
                tokio::task::spawn_blocking(move || request(&url, Some(&payload.to_string())))
                    .await
                    .unwrap_or_else(|error| Err(error.into()));
            let registered = reply
                .as_deref()
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Registered>(bytes).ok());
            if let Some(registered) = registered.filter(|result| !result.host.is_empty()) {
                return registered.host;
            }

            if delay < BACKOFF_THRESHOLD {
                delay *= 2;
            }
            let asked = reply.as_ref().err().and_then(retry_after);
            tokio::time::sleep(delay.max(asked.unwrap_or_default())).await;
        }
    }

    async fn fetch_notices(url: String, events: mpsc::Sender<IncomingEvent>) {
        if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || download(&url, None)).await {
            let _ = events.send(IncomingEvent::ServerNotices(bytes)).await;
        }
    }
}

#[derive(Debug)]
pub(super) struct Refused {
    pub(super) code: u32,
    pub(super) wait: Option<Duration>,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HTTP {}", self.code)
    }
}

impl std::error::Error for Refused {}

pub(super) fn retry_after(error: &anyhow::Error) -> Option<Duration> {
    error.downcast_ref::<Refused>()?.wait
}

pub(super) fn wait_header(line: &[u8]) -> Option<Duration> {
    let (name, value) = std::str::from_utf8(line).ok()?.split_once(':')?;
    let seconds = value.trim().parse().ok()?;
    name.eq_ignore_ascii_case("retry-after")
        .then(|| Duration::from_secs(seconds).min(LONGEST_WAIT))
}

pub(crate) fn download(url: &str, body: Option<&str>) -> Option<Vec<u8>> {
    request(url, body).ok()
}

pub(super) fn request(url: &str, body: Option<&str>) -> anyhow::Result<Vec<u8>> {
    let mut request = Easy::new();
    request.url(url)?;
    request.useragent(super::USER_AGENT)?;
    request.timeout(REQUEST_TIMEOUT)?;
    request.follow_location(false)?;
    request.max_filesize(MAX_BODY_BYTES as u64)?;
    if let Some(body) = body {
        request.ip_resolve(IpResolve::V4)?;
        request.post_fields_copy(body.as_bytes())?;
    }
    let mut bytes = Vec::new();
    let mut wait = None;
    {
        let mut transfer = request.transfer();
        transfer.header_function(|line| {
            wait = wait_header(line).or(wait);
            true
        })?;
        transfer.write_function(|chunk| {
            if bytes.len() + chunk.len() > MAX_BODY_BYTES {
                return Ok(0);
            }
            bytes.extend_from_slice(chunk);
            Ok(chunk.len())
        })?;
        transfer.perform()?;
    }
    let code = request.response_code()?;
    anyhow::ensure!((200..300).contains(&code), Refused { code, wait });
    Ok(bytes)
}

#[cfg(test)]
mod tests;
