use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

const DICTIONARY: &str = "e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6";
const REVISION: &str = "bb4991a608977650e59c647961dcf39d7ea98599";
const BASE_HASH: &str = "5f1b6d1196577e1678255b98eb3701ce17acec6e11fb2730166cefebf7809b33";
const HOST_HASH: &str = "6fef8c145dfc190dbd5e7ec1d6c87921d45763afec8830276b69f98ea2ab0172";
const ARCHIVE_HASH: &str = "f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = [0; 65536];
    loop {
        let size = file.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        sha.update(&buffer[..size]);
    }
    Ok(hex(&sha.finalize()))
}

fn system(name: &str) -> Result<Command> {
    let windows = env::var_os("SystemRoot").context("Missing Windows SystemRoot")?;
    Ok(Command::new(
        PathBuf::from(windows).join("System32").join(name),
    ))
}

fn download(url: &str, path: &Path) -> Result<()> {
    println!("Downloading {url}");
    let status = system("curl.exe")?
        .args([
            "-q",
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--retry",
            "2",
            "--max-time",
            "300",
            "--output",
        ])
        .arg(path)
        .arg(url)
        .status()
        .context("Cannot start Windows curl.exe")?;
    ensure!(status.success(), "Download failed for {url}");
    Ok(())
}

fn unpack(url: &str, hash: &str, target: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("download");
    download(url, &file)?;
    ensure!(digest(&file)? == hash, "Archive SHA-256 mismatch for {url}");
    let status = system("tar.exe")?
        .arg("-xf")
        .arg(&file)
        .arg("-C")
        .arg(target)
        .status()
        .context("Cannot start Windows tar.exe")?;
    ensure!(
        status.success(),
        "Extraction failed. Use Windows 11 with ZIP and 7z support."
    );
    Ok(())
}

fn install(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Missing parent folder")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn dictionary(root: &Path) -> Result<()> {
    let target = root.join("onesync-dictionary.bin");
    if target.try_exists()? {
        ensure!(
            digest(&target)? == DICTIONARY,
            "Existing OneSync dictionary failed SHA-256 validation"
        );
        return Ok(());
    }
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("dict.h");
    download(
        "https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h",
        &file,
    )?;
    let header = fs::read_to_string(file)?;
    let bytes = header
        .split("0x")
        .skip(1)
        .filter_map(|s| u8::from_str_radix(s.get(..2)?, 16).ok())
        .collect::<Vec<_>>();
    ensure!(
        bytes.len() == 65536 && hex(&Sha256::digest(&bytes)) == DICTIONARY,
        "Downloaded OneSync dictionary failed validation"
    );
    install(&target, &bytes)
}

fn resources(root: &Path) -> Result<()> {
    let mut missing = Vec::new();
    for (folder, names) in [
        (
            "[managers]/mapmanager",
            "fxmanifest.lua mapmanager_shared.lua mapmanager_client.lua mapmanager_server.lua",
        ),
        ("[managers]/spawnmanager", "fxmanifest.lua spawnmanager.lua"),
        (
            "[gamemodes]/basic-gamemode",
            "fxmanifest.lua basic_client.lua",
        ),
        (
            "[gamemodes]/[maps]/fivem-map-hipster",
            "fxmanifest.lua map.lua",
        ),
        (
            "[system]/baseevents",
            "fxmanifest.lua server.lua deathevents.lua vehiclechecker.lua",
        ),
    ] {
        for name in names.split_whitespace() {
            let path = Path::new("resources").join(folder).join(name);
            if !root.join(&path).try_exists()? {
                missing.push(path);
            }
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let temp = tempfile::tempdir()?;
    unpack(
        &format!("https://codeload.github.com/citizenfx/cfx-server-data/zip/{REVISION}"),
        BASE_HASH,
        temp.path(),
    )?;
    let source = temp.path().join(format!("cfx-server-data-{REVISION}"));
    for file in missing {
        install(&root.join(&file), &fs::read(source.join(file))?)?;
    }
    Ok(())
}

fn node_runtime(root: &Path) -> Result<()> {
    let node = root.join("node.exe");
    const NODE_HASH: &str = "14c768f33959dd5678c37be4d8c31784f6821dedd3b7fe49831858d6d1345623";
    if !node.try_exists()? {
        let file = tempfile::NamedTempFile::new_in(root)?.into_temp_path();
        download("https://nodejs.org/dist/v26.14.0/win-x64/node.exe", &file)?;
        ensure!(
            digest(&file)? == NODE_HASH,
            "Node download SHA-256 mismatch"
        );
        file.persist_noclobber(&node)?;
    }
    ensure!(
        digest(&node)? == NODE_HASH,
        "Unexpected portable Node executable"
    );
    Ok(())
}

fn dashboard_resources(runtime: &Path) -> Result<()> {
    const ASSETS: &[&str] = &[
        "monitor/resource/shared.lua",
        "monitor/resource/cl_main.lua",
        "monitor/resource/menu/client/cl_base.lua",
        "monitor/resource/menu/client/cl_functions.lua",
        "monitor/nui/index.html",
        "monitor/nui/index.css",
        "monitor/nui/index.js",
        "monitor/nui/images/txadmin-redm.png",
        "monitor/nui/images/txadmin.png",
        "monitor/nui/sounds/announcement.mp3",
        "monitor/nui/sounds/message.mp3",
        "monitor/nui/sounds/warning_open.mp3",
        "monitor/nui/sounds/warning_pulse.mp3",
        "chat/fxmanifest.lua",
        "chat/cl_chat.lua",
        "chat/sv_chat.lua",
        "chat/dist/chat.js",
        "chat/dist/index.css",
        "chat/dist/ui.html",
        "chat/html/vendor/animate.3.5.2.min.css",
        "chat/html/vendor/flexboxgrid.6.3.1.min.css",
        "chat/html/vendor/latofonts.css",
        "chat/html/vendor/fonts/LatoBold.woff2",
        "chat/html/vendor/fonts/LatoBold2.woff2",
        "chat/html/vendor/fonts/LatoLight.woff2",
        "chat/html/vendor/fonts/LatoLight2.woff2",
        "chat/html/vendor/fonts/LatoRegular.woff2",
        "chat/html/vendor/fonts/LatoRegular2.woff2",
    ];
    const SHA256: &str = "effd03e0301b573c7210711a05f4b6b11c585c99ab7770134fdc9befa7dcb7ee";
    let target = runtime.join("rust-resources");
    let existing = target.try_exists()?;
    let source = if existing {
        target.canonicalize()?
    } else {
        runtime.join("citizen/system_resources").canonicalize()?
    };
    ensure!(
        source.starts_with(runtime.canonicalize()?),
        "Invalid dashboard resources path"
    );
    let stage = tempfile::tempdir_in(runtime)?;
    let mut sha = Sha256::new();
    for file in ASSETS {
        let path = source.join(file).canonicalize()?;
        ensure!(
            path.starts_with(&source) && path.metadata()?.len() <= 4 * 1024 * 1024,
            "Invalid system resource {file}"
        );
        let bytes = fs::read(&path)?;
        sha.update(file.as_bytes());
        sha.update([0]);
        sha.update(&bytes);
        sha.update([0]);
        if !existing {
            install(&stage.path().join(file), &bytes)?;
        }
    }
    ensure!(
        hex(&sha.finalize()) == SHA256,
        "Dashboard client or system chat failed SHA-256 validation"
    );
    for (name, data) in [
        (
            "monitor/fxmanifest.lua",
            include_bytes!("../../tools/portable/dashboard-monitor.lua").as_slice(),
        ),
        (
            "monitor/server.lua",
            include_bytes!("../../tools/portable/monitor/server.lua").as_slice(),
        ),
    ] {
        if existing {
            let path = source.join(name).canonicalize()?;
            ensure!(
                path.starts_with(&source),
                "Unexpected dashboard resource {name}"
            );
            let current = digest(&path)?;
            if name == "monitor/server.lua"
                && matches!(
                    current.as_str(),
                    "21caca55450a0d8b73d639defd1bf1bda1e3e1d60f03703a7a25404ccd275d35"
                        | "0216f6d10fa7c8dc63b4c95c068da6049a396199c6e690d02b4e45061a6e2030"
                )
            {
                let mut update = tempfile::NamedTempFile::new_in(
                    path.parent().context("missing monitor directory")?,
                )?;
                update.write_all(data)?;
                update.persist(&path)?;
            } else {
                ensure!(
                    current == hex(&Sha256::digest(data)),
                    "Unexpected dashboard resource {name}"
                );
            }
        } else {
            install(&stage.path().join(name), data)?;
        }
    }
    if !existing {
        fs::rename(stage.path(), target)?;
    }
    Ok(())
}

fn dashboard(root: &Path, port: u16) -> Result<()> {
    ensure!(port > 0, "Invalid txAdmin port");
    let runtime = root.join("txRuntime");
    let host = runtime.join("txAdmin.exe");
    if !runtime.try_exists()? {
        println!(
            "Installing the official FXServer 38781 runtime for the txAdmin dashboard in txRuntime. The game server runs on Rust."
        );
        let stage = tempfile::tempdir_in(root)?;
        unpack(
            "https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z",
            ARCHIVE_HASH,
            stage.path(),
        )?;
        fs::rename(
            stage.path().join("FXServer.exe"),
            stage.path().join("txAdmin.exe"),
        )?;
        fs::rename(stage.path(), &runtime)?;
    }
    ensure!(
        digest(&host)? == HOST_HASH,
        "Unexpected txAdmin host executable"
    );
    dashboard_resources(&runtime).context("Failed to prepare dashboard resources")?;
    let child = runtime.join("FXServer.exe");
    let binary = root.join("fxserver-rust.exe");
    if !child.try_exists()? || digest(&child)? != digest(&binary)? {
        let mut staged = tempfile::NamedTempFile::new_in(&runtime)?;
        io::copy(&mut fs::File::open(binary)?, &mut staged)?;
        staged.persist(child)?;
    }
    let data = root.join("txData");
    let config = data.join("default/config.json");
    if !config.try_exists()? {
        let settings = serde_json::json!({
            "version": 2,
            "server": {"dataPath":root, "autoStart":true, "onesync":"legacy"},
            "general": {"serverName":"FxServer-Rust"},
            "gameFeatures": {"menuEnabled":false}
        });
        install(&config, &serde_json::to_vec_pretty(&settings)?)?;
    }
    println!("Open http://127.0.0.1:{port} to set up txAdmin.");
    let status = Command::new(host)
        .current_dir(runtime)
        .env("TXHOST_DATA_PATH", data)
        .env("TXHOST_INTERFACE", "127.0.0.1")
        .env("TXHOST_TXA_PORT", port.to_string())
        .status()?;
    ensure!(status.success(), "txAdmin exited with {status}");
    Ok(())
}

fn main() -> Result<()> {
    let root = env::current_dir()?;
    ensure!(
        root.join("fxserver-rust.exe").is_file(),
        "Run from the extracted release directory"
    );
    dictionary(&root).context("Failed to prepare the OneSync dictionary")?;
    resources(&root).context("Failed to install base resources")?;
    node_runtime(&root).context("Failed to prepare the portable Node runtime")?;
    if env::args_os().nth(1).as_deref() == Some("txadmin".as_ref()) {
        let port = env::args()
            .nth(2)
            .map(|value| value.parse::<u16>())
            .transpose()
            .context("Invalid txAdmin port")?
            .unwrap_or(40120);
        dashboard(&root, port).context("Failed to run txAdmin")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_corrupt_dictionary_and_preserves_user_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("onesync-dictionary.bin");
        install(&path, b"existing")?;
        assert!(dictionary(dir.path()).is_err());
        assert!(install(&path, b"replacement").is_err());
        assert_eq!(fs::read(path)?, b"existing");
        Ok(())
    }
}
