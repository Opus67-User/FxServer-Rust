use std::{collections::BTreeMap, path::Path, time::Duration};

use anyhow::Context;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::registration::{Registration, download, request, retry_after};
use crate::{
    config::{SharedStartupState, StartupState},
    escrow::{OriginalServer, RATE_LIMITED, delay},
};

const PROFILE_URL: &str = "https://frontend.cfx-services.net/api/servers/single/";
const IMAGE_URL: &str = "https://cfx-server-metadata.cfx-services.net/";
const UNCONFIGURED: &str = "Missing server data";
const REJECTED: &str = "Invalid server";
const FIELDS: [&str; 5] = [
    "sv_projectName",
    "sv_projectDesc",
    "tags",
    "locale",
    "banner_detail",
];
const REGISTRATION_TIMEOUT: Duration = Duration::from_secs(60);
const PROFILE_TIMEOUT: Duration = Duration::from_secs(300);
const PUBLISH_DELAY: Duration = Duration::from_secs(60);
const LISTING_CHECK: Duration = Duration::from_secs(75);
const LISTING_CHECKS: usize = 8;
const POLL: Duration = Duration::from_secs(3);
const FRESH: Duration = Duration::from_secs(600);

#[derive(Deserialize)]
struct Listed {
    #[serde(rename = "Data")]
    data: Server,
}

#[derive(Deserialize)]
struct Server {
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    server: String,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    vars: Map<String, Value>,
}

#[derive(Default, Deserialize, PartialEq, Serialize)]
struct Profile {
    hostname: Option<String>,
    vars: BTreeMap<String, String>,
    icon_url: Option<String>,
    icon: Option<String>,
}

impl Profile {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let server = serde_json::from_slice::<Listed>(bytes).ok()?.data;
        if server.hostname.starts_with(REJECTED) {
            return None;
        }
        let configured = |value: &str| !value.trim().is_empty() && !value.starts_with(UNCONFIGURED);
        let text = |name: &str| {
            server
                .vars
                .get(name)
                .and_then(Value::as_str)
                .filter(|value| configured(value))
                .map(str::to_owned)
        };
        Some(Self {
            vars: FIELDS
                .into_iter()
                .filter_map(|name| Some((name.to_owned(), text(name)?)))
                .collect(),
            icon_url: text("icon_url").filter(|url| url.starts_with(IMAGE_URL)),
            hostname: Some(server.hostname).filter(|name| configured(name)),
            icon: None,
        })
    }

    fn apply(&self, previous: &Self, state: &mut StartupState) {
        if self.hostname != previous.hostname
            && let Some(hostname) = &self.hostname
        {
            state.set_convar(b"sv_hostname", hostname.as_bytes());
        }
        for (name, value) in &self.vars {
            if previous.vars.get(name) != Some(value) {
                state.set_server_info(name.as_bytes(), value.as_bytes());
            }
        }
        if self.icon != previous.icon
            && let Some(icon) = &self.icon
        {
            state.publish_server_icon(icon.clone());
        }
    }

    fn publish(&self, previous: &Self, state: &SharedStartupState) {
        self.apply(previous, &mut StartupState::write(state));
        if self.hostname != previous.hostname
            && let Some(name) = &self.hostname
        {
            crate::console::info!("Loaded the server profile from the Cfx Portal: {name}");
        }
    }

    fn load(path: &Path) -> Option<Self> {
        let mut profile: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        profile
            .vars
            .retain(|name, _| FIELDS.contains(&name.as_str()));
        Some(profile)
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        let directory = path.parent().context("missing server folder")?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|data| data.modified())
        .is_ok_and(|time| time.elapsed().is_ok_and(|age| age < FRESH))
}

pub(super) async fn retry<F: Future<Output = ()>>(
    state: &SharedStartupState,
    mut limited: bool,
    meanwhile: impl Fn() -> F,
) {
    let mut failures = 0;
    while limited {
        let pause = delay(failures);
        failures += 1;
        crate::console::error!(
            "Cfx limits license checks right now ({RATE_LIMITED}). The server loads the Portal profile again in {} seconds.",
            pause.as_secs()
        );
        tokio::select! {
            () = meanwhile() => return,
            () = tokio::time::sleep(pause) => {}
        }
        limited = load(state, false).await;
    }
}

pub(super) async fn load(state: &SharedStartupState, starting: bool) -> bool {
    if starting {
        tokio::task::spawn_blocking(|| {
            crate::escrow::remove_abandoned_folders(&std::env::temp_dir());
        });
    }
    let deadline = Instant::now() + REGISTRATION_TIMEOUT;
    let code = loop {
        if let Some(code) = StartupState::read(state).join_code() {
            break code;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let path = StartupState::read(state)
        .server_root
        .join(format!("cfx-profile-{code}.json"));
    let current = Profile::load(&path).unwrap_or_default();
    if starting {
        current.publish(&Profile::default(), state);
    }
    let mut limited = false;
    let (mut listed, mut wait) = listed_profile(&code).await;
    if listed.is_none() {
        if fresh(&path) {
            return false;
        }
        let mut original = start_original(state).await;
        let started = original.is_some();
        let mut deadline = Instant::now();
        if started {
            deadline += PROFILE_TIMEOUT;
        }
        while listed.is_none() && Instant::now() < deadline {
            if original.as_mut().is_some_and(|server| !server.running()) {
                limited = original.take().is_some_and(|server| server.rate_limited());
                deadline = deadline.min(Instant::now() + PUBLISH_DELAY);
            }
            if limited {
                break;
            }
            tokio::time::sleep(wait.unwrap_or_default().max(POLL)).await;
            (listed, wait) = listed_profile(&code).await;
        }
        drop(original);
        if started && let Some(registration) = Registration::configured(state, false) {
            registration.renew(state).await;
        }
    }
    match listed {
        Some(profile) => refresh(&current, profile, &path, state).await,
        None if limited => {}
        None => crate::console::error!(
            "The Cfx Portal profile is not available. Using the saved profile or server.cfg."
        ),
    }
    limited
}

async fn listed_profile(code: &str) -> (Option<Profile>, Option<Duration>) {
    let url = format!("{PROFILE_URL}{code}");
    match tokio::task::spawn_blocking(move || request(&url, None)).await {
        Ok(Ok(body)) => (Profile::parse(&body), None),
        Ok(Err(error)) => (None, retry_after(&error)),
        Err(_) => (None, None),
    }
}

async fn start_original(state: &SharedStartupState) -> Option<OriginalServer> {
    let (service, slots) = {
        let state = StartupState::read(state);
        (state.escrow.clone()?, state.text_convar("sv_maxclients"))
    };
    let started = tokio::task::spawn_blocking(move || service.start_original(&slots)).await;
    started.ok()?.unwrap_or_else(|error| {
        crate::console::error!("Could not start FXServer to read the Portal profile: {error:#}");
        None
    })
}

#[derive(Debug, PartialEq)]
enum Visibility {
    Public,
    Private,
    Refused(String),
    Original,
    Unknown,
}

impl Visibility {
    fn parse(body: Option<&[u8]>) -> Self {
        let listed = body.and_then(|body| serde_json::from_slice::<Listed>(body).ok());
        match listed.map(|listed| listed.data) {
            Some(server) if server.hostname.starts_with(REJECTED) => Self::Refused(server.hostname),
            Some(server) if !server.server.starts_with(crate::server::NAME) => Self::Original,
            Some(server) if server.private => Self::Private,
            Some(_) => Self::Public,
            None => Self::Unknown,
        }
    }
}

pub(super) async fn report_listing(state: SharedStartupState) {
    let mut seen = Visibility::Unknown;
    for _ in 0..LISTING_CHECKS {
        tokio::time::sleep(LISTING_CHECK).await;
        let Some(code) = StartupState::read(&state).join_code() else {
            continue;
        };
        seen = Visibility::parse(fetch(format!("{PROFILE_URL}{code}")).await.as_deref());
        match &seen {
            Visibility::Public => {
                crate::console::info!("Listed publicly: https://cfx.re/join/{code}");
                return;
            }
            Visibility::Refused(_) => break,
            Visibility::Private | Visibility::Original | Visibility::Unknown => {}
        }
    }
    match seen {
        Visibility::Refused(reason) => crate::console::error!(
            "Cfx refused this server in the public list: {reason}. Cfx decides which server programs it lists. Players can still join by address."
        ),
        Visibility::Private => crate::console::info!(
            "Cfx lists this server as private. Players can still join by address."
        ),
        Visibility::Original => crate::console::error!(
            "Cfx does not list this server yet. The private entry on its page belongs to the original FXServer that loads the Portal name and logo. Check that the TCP and UDP port of this server is open to the internet. Players can still join by address."
        ),
        Visibility::Public | Visibility::Unknown => crate::console::error!(
            "Cfx does not show this server in the public list. Check that its TCP and UDP port is open to the internet. Players can still join by address."
        ),
    }
}

async fn refresh(current: &Profile, mut profile: Profile, path: &Path, state: &SharedStartupState) {
    profile.icon.clone_from(&current.icon);
    if profile.icon_url != current.icon_url
        && let Some(url) = &profile.icon_url
    {
        match fetch(url.clone()).await {
            Some(image) => profile.icon = Some(STANDARD.encode(image)),
            None => profile.icon_url.clone_from(&current.icon_url),
        }
    }
    profile.publish(current, state);
    if let Err(error) = profile.save(path) {
        crate::console::error!("Could not save the Cfx Portal profile: {error:#}");
    }
}

async fn fetch(url: String) -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(move || download(&url, None))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;

    fn profile(hostname: &str, vars: Value) -> Profile {
        let body = serde_json::json!({"Data": {"hostname": hostname, "vars": vars}});
        Profile::parse(body.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn portal_values_replace_configured_ones_only_when_they_change() {
        let shared = StartupState::new(&ServerConfig::default());
        let mut state = StartupState::write(&shared);
        state.set_server_info(b"sv_projectName", b"From server.cfg");
        let first = profile(
            "Portal ő",
            serde_json::json!({
                "sv_projectName": "Tagline", "locale": "hu-HU", "tags": "",
                "sv_licenseKeyToken": "ignored", "icon_url": "https://example.invalid/icon",
            }),
        );
        assert!(first.icon_url.is_none());
        first.apply(&Profile::default(), &mut state);
        assert_eq!(state.text_convar("sv_hostname"), "Portal ő");
        let info = state.server_info();
        assert_eq!(info["sv_projectName"], "Tagline");
        assert_eq!(info["locale"], "hu-HU");
        assert!(!info.contains_key("tags"));
        assert!(!info.contains_key("sv_licenseKeyToken"));

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cfx-profile-code.json");
        assert!(Profile::load(&path).is_none());
        first.save(&path).unwrap();
        assert!(Profile::load(&path).unwrap() == first);

        state.set_convar(b"sv_hostname", b"Changed by a script");
        let second = profile("Portal ő", serde_json::json!({"sv_projectName": "New"}));
        second.apply(&first, &mut state);
        assert_eq!(state.text_convar("sv_hostname"), "Changed by a script");
        assert_eq!(state.text_convar("sv_projectName"), "New");
    }

    #[test]
    fn only_the_entry_of_this_server_counts_as_listed() {
        let entry = |server: &str, hostname: &str, private: bool| {
            let data = serde_json::json!({
                "Data": {"server": server, "hostname": hostname, "private": private}
            });
            Visibility::parse(Some(data.to_string().as_bytes()))
        };
        let own = format!("{} 0.1.0", crate::server::NAME);
        assert_eq!(entry(&own, "My server", false), Visibility::Public);
        assert_eq!(entry(&own, "My server", true), Visibility::Private);
        let original = "FXServer-master v1.0.0.38790 win32";
        assert_eq!(entry(original, "My server", true), Visibility::Original);
        let refused = "Invalid server (internal validation failed)";
        assert_eq!(
            entry("", refused, false),
            Visibility::Refused(refused.into())
        );
        assert_eq!(Visibility::parse(None), Visibility::Unknown);
    }

    #[tokio::test]
    async fn a_loaded_profile_counts_as_fresh_even_without_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cfx-profile-code.json");
        assert!(!fresh(&path));
        let state = StartupState::new(&ServerConfig::default());
        let loaded = || profile("Portal", serde_json::json!({}));
        loaded().save(&path).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(std::time::SystemTime::now() - FRESH * 2)
            .unwrap();
        drop(file);
        assert!(!fresh(&path));
        refresh(&loaded(), loaded(), &path, &state).await;
        assert!(fresh(&path));
    }

    #[test]
    fn empty_portal_fields_keep_the_configured_values() {
        let placeholder = "Missing server data (must be configured in Portal)";
        let empty = profile(
            placeholder,
            serde_json::json!({"sv_projectDesc": placeholder}),
        );
        assert!(empty == Profile::default());
        assert!(Profile::parse(b"not found").is_none());
        let rejected = br#"{"Data": {"hostname": "Invalid server (internal validation failed)"}}"#;
        assert!(Profile::parse(rejected).is_none());
    }
}
