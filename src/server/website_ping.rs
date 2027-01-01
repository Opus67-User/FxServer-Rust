use std::time::Duration;

use super::{
    listing,
    registration::{request, retry_after},
};
use crate::config::{SharedStartupState, StartupState, console_bool};

const ADDRESS: &str = "https://rust.fxserver.hu/admin/ping";
const INTERVAL: Duration = Duration::from_secs(60);

fn public_code(state: &StartupState) -> Option<String> {
    let wanted = state
        .convar(b"sv_websiteping")
        .is_none_or(|value| console_bool(&String::from_utf8_lossy(value)));
    (wanted && listing::requested(state))
        .then(|| state.join_code())
        .flatten()
}

pub(super) async fn run(state: SharedStartupState) {
    if !crate::portable::update::is_package() {
        return;
    }
    let mut announced = false;
    let mut wait = INTERVAL;
    loop {
        tokio::time::sleep(wait).await;
        wait = INTERVAL;
        let code = public_code(&StartupState::read(&state));
        let Some(code) = code else {
            continue;
        };
        if !announced {
            announced = true;
            crate::console::info!(
                "This server sends its join code ({code}) to the FxServer-Rust website once a minute. To stop it, add to server.cfg: set sv_websitePing false"
            );
        }
        let body = serde_json::json!({ "code": code }).to_string();
        let reply = tokio::task::spawn_blocking(move || request(ADDRESS, Some(&body))).await;
        if let Ok(Err(error)) = reply {
            wait = wait.max(retry_after(&error).unwrap_or_default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_public_server_that_did_not_turn_it_off_sends_its_code() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut state = StartupState::write(&state);
        state.set_convar(b"web_baseUrl", b"owner-abc123.users.cfx.re");
        assert_eq!(public_code(&state), None);
        state.set_convar(b"sv_master1", listing::PUBLIC_LIST.as_bytes());
        assert_eq!(public_code(&state).as_deref(), Some("abc123"));
        state.set_convar(b"sv_websitePing", b"false");
        assert_eq!(public_code(&state), None);
        state.set_convar(b"sv_websitePing", b"true");
        state.set_convar(b"web_baseUrl", b"");
        assert_eq!(public_code(&state), None);
    }
}
