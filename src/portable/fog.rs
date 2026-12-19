use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};

use super::transfer::{file_digest, transfer};

const MAP: &str = "fog-of-war.bin";
const URL: &str =
    "https://github.com/delululegend/FxServer-Rust/releases/download/v0.1.0-beta.7/fog-of-war.bin";
const SIZE: u64 = 686_469_948;
const SHA256: &str = "eb24aa47ebe0f91d7bd2e527ab5b10976ad0467a363ac40fdc39caf6e96f68be";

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
        .spawn(move || match install(&root, URL, SIZE, SHA256) {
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

fn install(root: &Path, url: &str, size: u64, hash: &str) -> Result<()> {
    let target = root.join(MAP);
    let staged = tempfile::Builder::new()
        .prefix("fog-of-war.bin.")
        .suffix(".tmp")
        .tempfile_in(root)?
        .into_temp_path();
    transfer(url, &staged, MAP, Some(size), |_| {})?;
    ensure!(fs::metadata(&staged)?.len() == size, "Incomplete download");
    ensure!(
        file_digest(&mut fs::File::open(&staged)?, MAP, |_| {})? == hash,
        "SHA-256 mismatch"
    );
    staged.persist_noclobber(target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn serve(data: &'static [u8]) -> Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/map", listener.local_addr()?);
        std::thread::spawn(move || -> io::Result<()> {
            let (mut client, _) = listener.accept()?;
            for line in BufReader::new(&client).lines() {
                if line?.is_empty() {
                    break;
                }
            }
            write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )?;
            client.write_all(data)
        });
        Ok(url)
    }

    #[test]
    fn fog_download_only_publishes_verified_files_and_preserves_a_racing_install() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(MAP);
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for data in [b"ab".as_slice(), b"abcd", b"xyz"] {
            assert!(install(dir.path(), &serve(data)?, 3, hash).is_err());
            assert!(fs::read_dir(dir.path())?.next().is_none());
        }
        install(dir.path(), &serve(b"abc")?, 3, hash)?;
        assert_eq!(fs::read(&target)?, b"abc");
        fs::write(&target, b"custom")?;
        assert!(install(dir.path(), &serve(b"abc")?, 3, hash).is_err());
        assert_eq!(fs::read(&target)?, b"custom");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
