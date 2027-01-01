use std::fs;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::transfer::transfer;
use crate::config::{SharedStartupState, StartupState, console_bool};

const CURRENT: &str = include_str!("release.txt");
const RELEASES: &str =
    "https://api.github.com/repos/Opus67-User/FxServer-Rust/releases?per_page=30";
const PAGE: &str = "https://github.com/Opus67-User/FxServer-Rust/releases/tag";
const PACKAGE: &str = if cfg!(windows) {
    "FXServer.exe"
} else {
    "FXServer-linux-x64.tar.gz"
};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn version(tag: &str) -> Option<[u32; 4]> {
    let tag = tag.trim().trim_start_matches('v');
    let (core, beta) = match tag.split_once("-beta.") {
        Some((core, beta)) => (core, beta.parse().ok()?),
        None => (tag, u32::MAX),
    };
    let mut parts = core.split('.').map(|part| part.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??, beta];
    parts.next().is_none().then_some(version)
}

fn newer(current: &str, releases: &[u8]) -> Result<Option<String>> {
    let current = version(current).context("invalid own version")?;
    let releases: Vec<Release> =
        serde_json::from_slice(releases).context("invalid release list on GitHub")?;
    Ok(releases
        .into_iter()
        .filter(|release| {
            !release.draft && release.assets.iter().any(|asset| asset.name == PACKAGE)
        })
        .filter_map(|release| Some((version(&release.tag_name)?, release.tag_name)))
        .filter(|(version, _)| *version > current)
        .max()
        .map(|(_, tag)| tag))
}

fn latest() -> Result<Option<String>> {
    let list = tempfile::NamedTempFile::new()?.into_temp_path();
    transfer(RELEASES, &list, "release list", None, |_| {})?;
    newer(CURRENT, &fs::read(&list)?)
}

pub(crate) fn is_package() -> bool {
    cfg!(any(fxserver_bundle, fxserver_escrow_host))
        || cfg!(target_os = "linux")
            && std::env::current_exe().is_ok_and(|exe| exe.with_file_name("start.sh").is_file())
}

fn wanted(state: &StartupState) -> bool {
    state
        .convar(b"sv_updatenotice")
        .is_none_or(|value| console_bool(&String::from_utf8_lossy(value)))
}

pub(crate) fn notify(state: &SharedStartupState) {
    if !is_package() || !wanted(&StartupState::read(state)) {
        return;
    }
    let state = state.clone();
    let _ = std::thread::Builder::new()
        .name("update-notice".into())
        .spawn(move || {
            if let Ok(Some(tag)) = latest()
                && wanted(&StartupState::read(&state))
            {
                crate::console::info!(
                    "^3A new FxServer-Rust is out: {tag} (this is v{}). Download: {PAGE}/{tag}^7",
                    CURRENT.trim()
                );
                crate::console::info!(
                    "To hide this message, add to server.cfg: set sv_updateNotice false"
                );
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(releases: &[(&str, bool, &str)]) -> Vec<u8> {
        let releases: Vec<_> = releases
            .iter()
            .map(|(tag, draft, asset)| {
                serde_json::json!({"tag_name": tag, "draft": draft, "assets": [{"name": asset}]})
            })
            .collect();
        serde_json::to_vec(&releases).unwrap()
    }

    #[test]
    fn only_a_newer_release_with_a_package_is_announced() -> Result<()> {
        let releases = list(&[
            ("fog-of-war", false, PACKAGE),
            ("v0.1.0-beta.101", true, PACKAGE),
            ("v0.1.0-beta.100", false, "notes.txt"),
            ("v0.1.0-beta.9", false, PACKAGE),
            ("v0.1.0-beta.48", false, PACKAGE),
            ("v0.1.0-beta.48\u{1b}[2J", false, PACKAGE),
        ]);
        let found = |current| newer(current, &releases);
        assert_eq!(found("0.1.0-beta.10")?.as_deref(), Some("v0.1.0-beta.48"));
        assert_eq!(found("0.1.0-beta.48")?, None);
        assert_eq!(found("0.1.0-beta.49")?, None);
        assert_eq!(found("0.1.0")?, None);
        let stable = list(&[("v0.1.0", false, PACKAGE)]);
        assert_eq!(newer("0.1.0-beta.48", &stable)?.as_deref(), Some("v0.1.0"));
        assert!(newer("0.1.0", b"{}").is_err());
        Ok(())
    }

    #[test]
    fn the_own_version_is_valid_and_the_notice_can_be_turned_off() {
        assert!(version(CURRENT).is_some());
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut state = StartupState::write(&state);
        assert!(wanted(&state));
        state.set_convar(b"sv_updateNotice", b"false");
        assert!(!wanted(&state));
    }
}
