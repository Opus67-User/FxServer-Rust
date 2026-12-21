use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use super::transfer::{file_digest, transfer};

const MAP: &str = "fog-of-war.bin";
const UPDATE: &str = "fog-of-war.bin.update";
const INSTALLED: &str = "fog-of-war.bin.sha256";
const RELEASES: &str =
    "https://api.github.com/repos/Opus67-User/FxServer-Rust/releases?per_page=100";
const MAX_SIZE: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

struct Map {
    url: String,
    size: u64,
    hash: String,
}

fn latest_map(root: &Path, releases: &str) -> Result<Map> {
    let list = tempfile::Builder::new()
        .prefix("fog-releases.")
        .tempfile_in(root)?
        .into_temp_path();
    transfer(releases, &list, "release list", None, |_| {})
        .context("cannot read the GitHub release list")?;
    select_map(&fs::read(&list)?)
}

fn select_map(releases: &[u8]) -> Result<Map> {
    let releases: Vec<Release> =
        serde_json::from_slice(releases).context("invalid GitHub release list")?;
    let asset = releases
        .into_iter()
        .filter(|release| !release.draft)
        .flat_map(|release| release.assets)
        .find(|asset| asset.name == MAP)
        .with_context(|| format!("no GitHub release contains {MAP}"))?;
    let hash = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .with_context(|| format!("GitHub lists no SHA-256 for {MAP}"))?
        .to_ascii_lowercase();
    ensure!(
        (1..=MAX_SIZE).contains(&asset.size),
        "invalid {MAP} size on GitHub"
    );
    Ok(Map {
        url: asset.browser_download_url,
        size: asset.size,
        hash,
    })
}

fn installed_record(map: &Map) -> String {
    format!("{} {}\n", map.hash, map.size)
}

fn installed(root: &Path) -> Option<(String, u64)> {
    let record = fs::read_to_string(root.join(INSTALLED)).ok()?;
    let (hash, size) = record.trim().split_once(' ')?;
    let size = size.parse().ok()?;
    (fs::metadata(root.join(MAP)).ok()?.len() == size).then(|| (hash.to_owned(), size))
}

pub(crate) fn activate_update(root: &Path) {
    let update = root.join(UPDATE);
    if !update.exists() {
        return;
    }
    let record = root.join(format!("{UPDATE}.sha256"));
    let result = if installed(root).is_some() || !root.join(MAP).exists() {
        fs::rename(&update, root.join(MAP)).and_then(|()| fs::rename(&record, root.join(INSTALLED)))
    } else {
        fs::remove_file(&update).and_then(|()| fs::remove_file(&record))
    };
    if let Err(error) = result {
        crate::console::info!("^3Warning: Cannot activate the new {MAP}: {error}^7");
    }
}

pub(crate) fn check_for_update(root: PathBuf) {
    if installed(&root).is_none() || root.join(UPDATE).exists() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("fog-update".into())
        .spawn(move || match download_update(&root, RELEASES) {
            Ok(true) => {
                crate::console::info!("Verified a new {MAP}. Restart the server to use it.")
            }
            Ok(false) => {}
            Err(error) => {
                crate::console::info!("^3Warning: Cannot update {MAP}: {error:#}^7");
            }
        });
}

fn download_update(root: &Path, releases: &str) -> Result<bool> {
    let map = latest_map(root, releases)?;
    if installed(root).is_none_or(|(hash, _)| hash == map.hash) {
        return Ok(false);
    }
    let staged = fetch(root, &map)?;
    fs::write(
        root.join(format!("{UPDATE}.sha256")),
        installed_record(&map),
    )?;
    staged.persist_noclobber(root.join(UPDATE))?;
    Ok(true)
}

pub(crate) fn unavailable(root: PathBuf, error: anyhow::Error) {
    let target = root.join(MAP);
    if !matches!(target.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        crate::console::info!("^3Warning: Fog of War disabled. Cannot load {MAP}: {error:#}^7");
        return;
    }
    crate::console::info!(
        "^3Warning: Fog of War disabled. {MAP} is missing. Downloading it from GitHub in the background.^7"
    );
    let worker = std::thread::Builder::new()
        .name("fog-download".into())
        .spawn(move || match install(&root, RELEASES) {
            Ok(()) => {
                crate::console::info!("Verified {MAP}. Restart the server to enable Fog of War.")
            }
            Err(error) => crate::console::info!(
                "^3Warning: Fog of War remains disabled. Could not install {MAP}: {error:#}^7"
            ),
        });
    if let Err(error) = worker {
        crate::console::info!("^3Warning: Cannot start {MAP} download: {error}^7");
    }
}

fn install(root: &Path, releases: &str) -> Result<()> {
    let map = latest_map(root, releases)?;
    fetch(root, &map)?.persist_noclobber(root.join(MAP))?;
    fs::write(root.join(INSTALLED), installed_record(&map))?;
    Ok(())
}

fn fetch(root: &Path, map: &Map) -> Result<tempfile::TempPath> {
    let staged = tempfile::Builder::new()
        .prefix("fog-of-war.bin.")
        .suffix(".tmp")
        .tempfile_in(root)?
        .into_temp_path();
    transfer(&map.url, &staged, MAP, Some(map.size), |_| {})?;
    ensure!(
        fs::metadata(&staged)?.len() == map.size,
        "Incomplete download"
    );
    ensure!(
        file_digest(&mut fs::File::open(&staged)?, MAP, |_| {})? == map.hash,
        "SHA-256 mismatch"
    );
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn serve(data: &'static [u8], size: usize, hash: &'static str) -> Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let base = format!("http://{}", listener.local_addr()?);
        let list = serde_json::to_vec(&serde_json::json!([
            {"draft": false, "assets": [{"name": "FXServer.exe", "size": 1, "digest": null,
                "browser_download_url": "http://127.0.0.1:1/wrong"}]},
            {"draft": false, "assets": [{"name": MAP, "size": size,
                "digest": format!("sha256:{hash}"), "browser_download_url": format!("{base}/map")}]},
        ]))?;
        std::thread::spawn(move || -> io::Result<()> {
            loop {
                let (mut client, _) = listener.accept()?;
                let mut lines = BufReader::new(&client).lines();
                let map = lines
                    .next()
                    .is_some_and(|line| line.is_ok_and(|line| line.contains("/map")));
                for line in lines {
                    if line?.is_empty() {
                        break;
                    }
                }
                let body = if map { data } else { list.as_slice() };
                write!(
                    client,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )?;
                client.write_all(body)?;
            }
        });
        Ok(format!("{base}/releases"))
    }

    #[test]
    fn fog_download_only_publishes_verified_files_and_preserves_a_racing_install() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(MAP);
        for data in [b"ab".as_slice(), b"abcd", b"xyz"] {
            assert!(install(dir.path(), &serve(data, 3, ABC)?).is_err());
            assert!(fs::read_dir(dir.path())?.next().is_none());
        }
        install(dir.path(), &serve(b"abc", 3, ABC)?)?;
        assert_eq!(fs::read(&target)?, b"abc");
        assert_eq!(installed(dir.path()), Some((ABC.to_owned(), 3)));
        fs::write(&target, b"custom")?;
        assert!(install(dir.path(), &serve(b"abc", 3, ABC)?).is_err());
        assert_eq!(fs::read(&target)?, b"custom");
        assert_eq!(installed(dir.path()), None);
        Ok(())
    }

    #[test]
    fn fog_updates_replace_only_downloaded_maps_at_the_next_start() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(MAP);
        let record = dir.path().join(INSTALLED);
        fs::write(&target, b"old")?;
        assert!(!download_update(dir.path(), &serve(b"abc", 3, ABC)?)?);
        fs::write(&record, "0000 3\n")?;
        assert!(download_update(dir.path(), &serve(b"abc", 3, ABC)?)?);
        assert_eq!(fs::read(&target)?, b"old");
        activate_update(dir.path());
        assert_eq!(fs::read(&target)?, b"abc");
        assert_eq!(installed(dir.path()), Some((ABC.to_owned(), 3)));
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        assert!(!download_update(dir.path(), &serve(b"abc", 3, ABC)?)?);
        Ok(())
    }

    #[test]
    fn a_verified_update_never_replaces_a_custom_map() -> Result<()> {
        for (record, expected) in [("0000 3\n", b"new"), ("0000 9\n", b"old")] {
            let dir = tempfile::tempdir()?;
            fs::write(dir.path().join(MAP), b"old")?;
            fs::write(dir.path().join(INSTALLED), record)?;
            fs::write(dir.path().join(UPDATE), b"new")?;
            fs::write(dir.path().join(format!("{UPDATE}.sha256")), "1111 3\n")?;
            activate_update(dir.path());
            assert_eq!(fs::read(dir.path().join(MAP))?, expected);
            assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        }
        Ok(())
    }

    #[test]
    fn fog_release_selection_requires_a_published_map_with_a_digest() {
        let asset = |digest: serde_json::Value, draft: bool| {
            serde_json::to_vec(&serde_json::json!([{"draft": draft, "assets": [{
                "name": MAP, "size": 3, "digest": digest, "browser_download_url": "https://x"
            }]}]))
            .unwrap()
        };
        let valid = serde_json::json!(format!("sha256:{ABC}"));
        assert_eq!(select_map(&asset(valid.clone(), false)).unwrap().hash, ABC);
        assert!(select_map(&asset(valid, true)).is_err());
        assert!(select_map(&asset(serde_json::Value::Null, false)).is_err());
        assert!(select_map(b"[]").is_err());
    }
}
