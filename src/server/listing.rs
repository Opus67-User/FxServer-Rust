use std::{
    io::Cursor,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

use curl::easy::{Easy, IpResolve, List};
use serde_json::{Value, json};
use tokio::{
    net::{UdpSocket, lookup_host},
    sync::watch,
    time::{Instant, timeout},
};

use super::status::StatusResponses;
use crate::config::{SharedStartupState, StartupState};

const INTERVAL: Duration = Duration::from_secs(180);
const MAX_REPLY: usize = 64 * 1024;
pub(crate) const PUBLIC_LIST: &str = "https://servers-frontend.fivem.net/api/serverlist/ingress";

pub(super) fn requested(state: &StartupState) -> bool {
    ["sv_master1", "sv_master2", "sv_master3"]
        .iter()
        .any(|name| state.text_convar(name) == PUBLIC_LIST)
}

pub(super) struct Listing {
    token: String,
    destinations: Vec<(String, bool)>,
    udp_destinations: Vec<String>,
}

impl Listing {
    pub(super) fn configured(state: &SharedStartupState, licensed: bool) -> Option<Self> {
        let state = StartupState::read(state);
        let token = match &state.escrow {
            Some(service) if !service.listing_token.is_empty() => service.listing_token.clone(),
            _ => std::env::var("CFX_LISTING_TOKEN").unwrap_or_default(),
        };
        Self::for_masters(&state, token, licensed)
    }

    fn for_masters(state: &StartupState, token: String, licensed: bool) -> Option<Self> {
        let mut private = true;
        let mut destinations = Vec::new();
        let mut udp_destinations = Vec::new();
        for name in ["sv_master1", "sv_master2", "sv_master3"] {
            let master = state.text_convar(name);
            if master == PUBLIC_LIST {
                private = false;
            } else if licensed {
                continue;
            } else if master.starts_with("https://") || master.starts_with("http://") {
                if !token.is_empty() {
                    destinations.push((master, private));
                }
            } else if !master.is_empty() {
                udp_destinations.push(master);
            }
        }
        if !private && !token.is_empty() {
            destinations.push((PUBLIC_LIST.to_owned(), false));
        }
        (!destinations.is_empty() || !udp_destinations.is_empty()).then_some(Self {
            token,
            destinations,
            udp_destinations,
        })
    }

    pub(super) fn has_udp(&self) -> bool {
        !self.udp_destinations.is_empty()
    }

    pub(super) async fn run(
        self,
        port: Option<u16>,
        udp: Option<UdpSocket>,
        status: watch::Receiver<StatusResponses>,
        state: SharedStartupState,
    ) {
        let mut problem = String::new();
        let mut first = true;
        let mut refresh = StartupState::read(&state).listing_refresh.subscribe();
        let mut next = Instant::now();
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(next) => {}
                result = refresh.changed() => if result.is_err() { return },
            }
            next = Instant::now() + INTERVAL;
            if let Some(udp) = &udp {
                for destination in &self.udp_destinations {
                    if !matches!(
                        timeout(Duration::from_secs(5), send_legacy(udp, destination)).await,
                        Ok(Ok(()))
                    ) {
                        eprintln!("Legacy server listing heartbeat failed");
                    }
                }
            }
            let Some(port) = port.filter(|_| !self.destinations.is_empty()) else {
                continue;
            };
            let fallback = status.borrow().fallback_data();
            let (ip, host, indirect, forced_private) = {
                let state = StartupState::read(&state);
                (
                    state.text_convar("sv_listingIpOverride"),
                    state.text_convar("sv_listingHostOverride"),
                    state.text_convar("sv_forceIndirectListing"),
                    state.listing_private,
                )
            };
            for (endpoint, private) in &self.destinations {
                let mut payload = json!({
                    "port": port,
                    "listingToken": &self.token,
                    "ipOverride": ip,
                    "private": forced_private || *private,
                    "fallbackData": fallback,
                });
                if !host.is_empty() {
                    payload["hostOverride"] = json!(host);
                    payload["forceIndirectListing"] =
                        json!(matches!(indirect.as_str(), "true" | "1"));
                }
                let endpoint = endpoint.clone();
                let sent = tokio::task::spawn_blocking(move || post(&endpoint, &payload)).await;
                let current = match sent {
                    Ok(Ok(reply)) if first => {
                        drop(reply);
                        String::new()
                    }
                    Ok(Ok(reply)) => query_error(&reply)
                        .map(|error| format!("Cfx could not check this server: {error}"))
                        .unwrap_or_default(),
                    Ok(Err(error)) => format!("Could not reach the server list: {error}"),
                    Err(error) => format!("Could not reach the server list: {error}"),
                };
                if !current.is_empty() && current != problem {
                    crate::console::error!("{current}");
                }
                problem = current;
            }
            first = false;
        }
    }
}

async fn send_legacy(socket: &UdpSocket, destination: &str) -> std::io::Result<()> {
    let host = destination.trim_start_matches('[').trim_end_matches(']');
    let target = if let Ok(ip) = host.parse::<IpAddr>() {
        SocketAddr::new(ip, 30110).to_string()
    } else if !destination.contains(':') {
        format!("{destination}:30110")
    } else {
        destination.to_owned()
    };
    let ipv4 = socket.local_addr()?.is_ipv4();
    let address = lookup_host(target)
        .await?
        .find(|address| address.is_ipv4() == ipv4)
        .ok_or(std::io::ErrorKind::AddrNotAvailable)?;
    socket
        .send_to(b"\xff\xff\xff\xffheartbeat DarkPlaces\n", address)
        .await?;
    Ok(())
}

fn query_error(reply: &[u8]) -> Option<String> {
    let reply: Value = serde_json::from_slice(reply).ok()?;
    let error = reply.get("lastError")?.as_str()?;
    let line = error.lines().next().unwrap_or_default().trim();
    (!line.is_empty()).then(|| line.chars().take(300).collect())
}

fn post(endpoint: &str, payload: &Value) -> anyhow::Result<Vec<u8>> {
    let mut request = Easy::new();
    request.url(endpoint)?;
    request.ip_resolve(IpResolve::V4)?;
    request.timeout(Duration::from_secs(5))?;
    request.follow_location(false)?;
    let mut headers = List::new();
    headers.append("Content-Type: application/json; charset=utf-8")?;
    request.http_headers(headers)?;
    let bytes = payload.to_string();
    request.post(true)?;
    request.post_field_size(bytes.len() as u64)?;
    let mut bytes = Cursor::new(bytes.as_bytes());
    let mut reply = Vec::new();
    {
        let mut transfer = request.transfer();
        transfer.read_function(|buffer| {
            std::io::Read::read(&mut bytes, buffer).map_err(|_| curl::easy::ReadError::Abort)
        })?;
        transfer.write_function(|body| {
            let room = MAX_REPLY - reply.len();
            reply.extend_from_slice(&body[..body.len().min(room)]);
            Ok(body.len())
        })?;
        transfer.perform()?;
    }
    let code = request.response_code()?;
    anyhow::ensure!((200..300).contains(&code), "HTTP {code}");
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;

    #[test]
    fn the_first_line_of_a_query_error_is_shown() {
        let reply = |error: &str| json!({ "lastError": error }).to_string();
        assert_eq!(
            query_error(reply("dial tcp 192.0.2.1:30120: i/o timeout\r\nstack").as_bytes()),
            Some("dial tcp 192.0.2.1:30120: i/o timeout".into())
        );
        for quiet in [reply(""), "{}".into(), "not JSON".into()] {
            assert_eq!(query_error(quiet.as_bytes()), None);
        }
    }

    #[test]
    fn licensed_listing_requires_explicit_cfx_master_and_never_relays_to_custom_masters() {
        let state = StartupState::new(&ServerConfig::default());
        let mut state = StartupState::write(&state);
        state.set_convar(b"sv_master1", b"https://example.invalid/");
        state.set_convar(b"sv_master3", b"127.0.0.1:30110");
        assert!(Listing::for_masters(&state, "fixture".into(), true).is_none());
        state.set_convar(b"sv_master2", PUBLIC_LIST.as_bytes());
        assert!(Listing::for_masters(&state, String::new(), true).is_none());
        let listing = Listing::for_masters(&state, "fixture".into(), true).unwrap();
        assert_eq!(listing.destinations, [(PUBLIC_LIST.to_owned(), false)]);
        assert!(!listing.has_udp());
    }
}
