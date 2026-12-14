use super::script_digest;
use anyhow::{Context, Result, ensure};

const OFFLINE_RELEASES: [&str; 2] = [
    "510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c",
    "b33b43cecc9114c3fb34cdb573003d2ce160c15c7efedefd98dbab6d7fa1c567",
];

pub(super) fn verify(source: &[u8], pin: Option<&str>, version: Option<&str>) -> Result<()> {
    let digest = script_digest(source);
    if let Some(expected) = pin {
        ensure!(
            digest.eq_ignore_ascii_case(expected),
            "Node script SHA-256 mismatch in oxmysql"
        );
    }
    if OFFLINE_RELEASES.contains(&digest.as_str()) {
        return Ok(());
    }
    let version = version
        .filter(|s| valid_version(s))
        .context("Expected a reviewed OxMySQL release with a numeric manifest version")?;
    ensure!(
        release_digest(version).with_context(|| format!(
            "Cannot verify OxMySQL {version} against the official release"
        ))? == digest,
        "Node script SHA-256 mismatch in oxmysql {version}. Install the original release"
    );
    Ok(())
}

fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|s| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()))
    }) && parts.next().is_none()
}

fn release_digest(version: &str) -> Result<String> {
    use std::{
        collections::BTreeMap,
        io::Read,
        process::{Command, Stdio},
        sync::{Mutex, OnceLock},
    };
    static RELEASES: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    let mut cache = RELEASES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(digest) = cache.get(version) {
        return Ok(digest.clone());
    }
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("oxmysql.zip");
    #[cfg(windows)]
    let system = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").context("Missing Windows SystemRoot")?,
    )
    .join("System32");
    #[cfg(not(windows))]
    let system = std::path::Path::new("/usr/bin");
    let status = Command::new(system.join("curl"))
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "12",
            "--max-filesize",
            "8388608",
            "--output",
        ])
        .arg(&archive)
        .arg(format!(
            "https://github.com/overextended/oxmysql/releases/download/v{version}/oxmysql.zip"
        ))
        .status()?;
    ensure!(status.success(), "OxMySQL release download failed");
    let mut child = Command::new(system.join("tar"))
        .args(["-xOf"])
        .arg(&archive)
        .arg("oxmysql/dist/build.js")
        .stdout(Stdio::piped())
        .spawn()?;
    let mut bundle = Vec::new();
    let read = child
        .stdout
        .take()
        .context("missing archive output")?
        .take(super::SOURCE_FILE_LIMIT + 1)
        .read_to_end(&mut bundle);
    let status = child.wait()?;
    ensure!(
        status.success() && read? as u64 <= super::SOURCE_FILE_LIMIT && !bundle.is_empty(),
        "Invalid OxMySQL release"
    );
    let digest = script_digest(&bundle);
    cache.insert(version.to_owned(), digest.clone());
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numeric_release_tags_are_valid() {
        assert!(valid_version("2.15.0"));
        for invalid in [
            "",
            "2.15",
            "2.15.",
            "../v1",
            "2.15.0/extra",
            "2.15.0.1",
            "2.15.0?",
        ] {
            assert!(!valid_version(invalid));
        }
    }

    #[test]
    #[ignore = "downloads the official OxMySQL release"]
    fn verifies_upstream_release_and_rejects_modified_source() -> Result<()> {
        assert_eq!(release_digest("2.15.0")?, OFFLINE_RELEASES[1]);
        assert!(verify(b"modified", None, Some("2.15.0")).is_err());
        Ok(())
    }
}
