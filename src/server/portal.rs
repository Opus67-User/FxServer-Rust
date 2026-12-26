use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::registration::download;
use crate::config::{SharedStartupState, StartupState};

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
const FIRST_RETRY: Duration = Duration::from_secs(3);
const REFRESH: Duration = Duration::from_secs(180);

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
    vars: Map<String, Value>,
}

#[derive(Default, PartialEq)]
struct Profile {
    hostname: Option<String>,
    vars: Vec<(&'static str, String)>,
    icon_url: Option<String>,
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
                .filter_map(|name| Some((name, text(name)?)))
                .collect(),
            icon_url: text("icon_url").filter(|url| url.starts_with(IMAGE_URL)),
            hostname: Some(server.hostname).filter(|name| configured(name)),
        })
    }

    fn apply(&self, previous: &Self, state: &mut StartupState) {
        if self.hostname != previous.hostname
            && let Some(hostname) = &self.hostname
        {
            state.set_convar(b"sv_hostname", hostname.as_bytes());
        }
        for field in &self.vars {
            if !previous.vars.contains(field) {
                state.set_server_info(field.0.as_bytes(), field.1.as_bytes());
            }
        }
    }
}

pub(super) async fn run(state: SharedStartupState) {
    let mut current = Profile::default();
    let mut delay = FIRST_RETRY;
    loop {
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(REFRESH);
        let Some(code) = StartupState::read(&state).join_code() else {
            continue;
        };
        let Some(mut profile) = fetch(format!("{PROFILE_URL}{code}"))
            .await
            .as_deref()
            .and_then(Profile::parse)
        else {
            continue;
        };
        delay = REFRESH;
        if profile == current {
            continue;
        }
        profile.apply(&current, &mut StartupState::write(&state));
        if profile.hostname != current.hostname
            && let Some(name) = &profile.hostname
        {
            crate::console::info!("Loaded the server profile from the Cfx Portal: {name}");
        }
        if profile.icon_url != current.icon_url
            && let Some(url) = &profile.icon_url
        {
            match fetch(url.clone()).await {
                Some(image) => {
                    StartupState::write(&state).publish_server_icon(STANDARD.encode(image));
                }
                None => profile.icon_url.clone_from(&current.icon_url),
            }
        }
        current = profile;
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

        state.set_convar(b"sv_hostname", b"Changed by a script");
        let second = profile("Portal ő", serde_json::json!({"sv_projectName": "New"}));
        second.apply(&first, &mut state);
        assert_eq!(state.text_convar("sv_hostname"), "Changed by a script");
        assert_eq!(state.text_convar("sv_projectName"), "New");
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
