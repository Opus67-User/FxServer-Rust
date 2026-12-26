pub(crate) mod notices;

use std::time::Duration;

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
        let mut delay = RETRY_DELAY;
        loop {
            let url = self.register_url.clone();
            let ip = StartupState::read(&state).text_convar("sv_listingIpOverride");
            let payload = json!({
                "token": self.nucleus_token,
                "port": port.to_string(),
                "ipOverride": ip,
            });
            let body =
                tokio::task::spawn_blocking(move || download(&url, Some(&payload.to_string())))
                    .await
                    .ok()
                    .flatten();
            let registered = body
                .as_deref()
                .and_then(|bytes| serde_json::from_slice::<Registered>(bytes).ok());
            if let Some(registered) = registered.filter(|result| !result.host.is_empty()) {
                if events
                    .send(IncomingEvent::NucleusConnected(registered.host))
                    .await
                    .is_ok()
                {
                    Self::fetch_notices(self.notices_url, events).await;
                }
                return;
            }

            if delay < BACKOFF_THRESHOLD {
                delay *= 2;
            }
            tokio::select! {
                () = tokio::time::sleep(delay) => {}
                () = events.closed() => return,
            }
        }
    }

    async fn fetch_notices(url: String, events: mpsc::Sender<IncomingEvent>) {
        if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || download(&url, None)).await {
            let _ = events.send(IncomingEvent::ServerNotices(bytes)).await;
        }
    }
}

pub(crate) fn download(url: &str, body: Option<&str>) -> Option<Vec<u8>> {
    let mut request = Easy::new();
    request.url(url).ok()?;
    request.timeout(REQUEST_TIMEOUT).ok()?;
    request.follow_location(false).ok()?;
    request.fail_on_error(true).ok()?;
    request.max_filesize(MAX_BODY_BYTES as u64).ok()?;
    if let Some(body) = body {
        request.ip_resolve(IpResolve::V4).ok()?;
        request.post_fields_copy(body.as_bytes()).ok()?;
    }
    let mut bytes = Vec::new();
    {
        let mut transfer = request.transfer();
        transfer
            .write_function(|chunk| {
                if bytes.len() + chunk.len() > MAX_BODY_BYTES {
                    return Ok(0);
                }
                bytes.extend_from_slice(chunk);
                Ok(chunk.len())
            })
            .ok()?;
        transfer.perform().ok()?;
    }
    (200..300)
        .contains(&request.response_code().ok()?)
        .then_some(bytes)
}

#[cfg(test)]
mod tests;
