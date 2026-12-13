use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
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
const ARCHIVE_URL: &str = "https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z";
const ARCHIVE_HASH: &str = "f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624";
const WMIC_URL: &str =
    "https://download.microsoft.com/download/1f01d660-d821-49b3-b247-7bc2fe9f4561/wmic_dlc.zip";
const WMIC_HASH: &str = "6b968f0ae8fbb166e7bbf28544099cc002c03c9138de3e25b7c02dc2853b1009";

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
            "--silent",
            "--show-error",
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

fn powershell_encoded(script: &str) -> String {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    STANDARD.encode(utf16)
}

fn ensure_wmic(wmic: &Path) -> Result<()> {
    if wmic.is_file() {
        return Ok(());
    }

    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("wmic_dlc.zip");
    download(WMIC_URL, &archive)?;
    ensure!(
        digest(&archive)? == WMIC_HASH,
        "WMIC archive SHA-256 mismatch"
    );

    let archive = archive
        .to_str()
        .context("Invalid path to the downloaded WMIC archive")?
        .replace('\'', "''");
    let install = powershell_encoded(&format!(
        "$sourceArchive = '{archive}'\n$expectedHash = '{WMIC_HASH}'\n{}",
        include_str!("../../tools/portable/install-wmic.ps1")
    ));
    let elevate = powershell_encoded(&format!(
        "$ErrorActionPreference = 'Stop'\n\
         $ProgressPreference = 'SilentlyContinue'\n\
         $system = [Environment]::GetFolderPath('System')\n\
         $powershell = Join-Path $system 'WindowsPowerShell\\v1.0\\powershell.exe'\n\
         $process = Start-Process -FilePath $powershell -WorkingDirectory $system \
             -ArgumentList '-NoProfile -NonInteractive -EncodedCommand {install}' \
             -Verb RunAs -WindowStyle Hidden -Wait -PassThru\n\
         exit $process.ExitCode"
    ));
    println!("WMIC is missing. Windows may ask for administrator approval to install it.");
    let status = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &elevate])
        .status()
        .context("Cannot start the WMIC installer")?;
    ensure!(status.success(), "WMIC installation exited with {status}");
    ensure!(
        wmic.is_file(),
        "WMIC executable is still missing after installation"
    );
    println!("WMIC is installed.");
    Ok(())
}

fn prepare_wmic() -> Result<()> {
    let command = system("wbem/wmic.exe")?;
    ensure_wmic(Path::new(command.get_program()))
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
    const MENU: &[&str] = &[
        "resource/cl_playerlist.lua",
        "resource/menu/client/cl_webpipe.lua",
        "resource/menu/client/cl_instructional_ui.lua",
        "resource/menu/client/cl_main_page.lua",
        "resource/menu/client/cl_vehicle.lua",
        "resource/menu/client/cl_player_ids.lua",
        "resource/menu/client/cl_ptfx.lua",
        "resource/menu/client/cl_player_mode.lua",
        "resource/menu/client/cl_spectate.lua",
        "resource/menu/client/cl_trollactions.lua",
        "resource/menu/client/cl_freeze.lua",
        "resource/menu/vendor/freecam/utils.lua",
        "resource/menu/vendor/freecam/config.lua",
        "resource/menu/vendor/freecam/main.lua",
        "resource/menu/vendor/freecam/camera.lua",
        "resource/menu/server/sv_functions.lua",
        "resource/menu/server/sv_main_page.lua",
        "resource/menu/server/sv_vehicle.lua",
        "resource/menu/server/sv_freeze_player.lua",
        "resource/menu/server/sv_trollactions.lua",
        "resource/menu/server/sv_player_modal.lua",
        "resource/menu/server/sv_spectate.lua",
        "resource/menu/server/sv_player_mode.lua",
    ];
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
    let monitor = source.join("monitor");
    let script_hash = |name: &str| -> Result<String> {
        let path = monitor.join(name).canonicalize()?;
        ensure!(
            path.starts_with(&monitor) && path.metadata()?.len() <= 256 * 1024,
            "Invalid monitor script {name}"
        );
        Ok(hex(&Sha256::digest(
            fs::read_to_string(path)?.replace("\r\n", "\n"),
        )))
    };
    let upgrade = existing
        && script_hash("fxmanifest.lua")?
            == "8f52cad4654a52ef3539d20b3200e6cd9721fb543d1a4d4a55b83a9cfb632c00";
    if upgrade {
        ensure!(
            matches!(
                script_hash("server.lua")?.as_str(),
                "21caca55450a0d8b73d639defd1bf1bda1e3e1d60f03703a7a25404ccd275d35"
                    | "0666a65ca7129d6d606c1e338763afda7196341ae8e51ec5d6b7262164e51de5"
            ),
            "Modified monitor server script"
        );
    }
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
        if !existing || (upgrade && file.starts_with("monitor/")) {
            install(&stage.path().join(file), &bytes)?;
        }
    }
    ensure!(
        hex(&sha.finalize()) == SHA256,
        "Dashboard client or system chat failed SHA-256 validation"
    );
    let menu_root = if upgrade {
        runtime
            .join("citizen/system_resources/monitor")
            .canonicalize()?
    } else {
        monitor.canonicalize()?
    };
    ensure!(
        menu_root.starts_with(runtime.canonicalize()?),
        "Invalid monitor path"
    );
    let mut sha = Sha256::new();
    for file in MENU {
        let path = menu_root.join(file).canonicalize()?;
        ensure!(
            path.starts_with(&menu_root) && path.metadata()?.len() <= 256 * 1024,
            "Invalid menu asset {file}"
        );
        let bytes = fs::read(&path)?;
        sha.update(file.as_bytes());
        sha.update([0]);
        sha.update(&bytes);
        sha.update([0]);
        if !existing || upgrade {
            install(&stage.path().join("monitor").join(file), &bytes)?;
        }
    }
    ensure!(
        hex(&sha.finalize()) == "7840bba3684683b935a7a45ab0a87eaa9d5c219176c106b3d7610876a81d94b8",
        "Unexpected txAdmin menu assets"
    );
    let mut server_update = None;
    for (name, data) in [
        (
            "fxmanifest.lua",
            include_bytes!("../../tools/portable/dashboard-monitor.lua").as_slice(),
        ),
        (
            "server.lua",
            include_bytes!("../../tools/portable/monitor/server.lua").as_slice(),
        ),
        (
            "menu.lua",
            include_bytes!("../../tools/portable/monitor/menu.lua").as_slice(),
        ),
    ] {
        if existing && !upgrade {
            let hash = script_hash(name)?;
            if name == "server.lua"
                && hash == "ac5a9e5adf321372af59545159bb64934db177f3d2f5967548cfd03557ff0cc6"
            {
                server_update = Some(data);
                continue;
            }
            ensure!(
                hash == hex(&Sha256::digest(
                    std::str::from_utf8(data)?.replace("\r\n", "\n")
                )),
                "Unexpected dashboard resource {name}"
            );
        } else {
            install(&stage.path().join("monitor").join(name), data)?;
        }
    }
    if let Some(data) = server_update {
        let mut update = tempfile::NamedTempFile::new_in(&monitor)?;
        update.write_all(data)?;
        update.persist(monitor.join("server.lua"))?;
    } else if upgrade {
        let replacement = stage.path().join("monitor");
        let backup = runtime.join("monitor-before-menu");
        ensure!(!backup.try_exists()?, "Monitor backup already exists");
        fs::rename(&monitor, &backup)?;
        if let Err(error) = fs::rename(replacement, &monitor) {
            fs::rename(backup, &monitor)?;
            return Err(error.into());
        }
    } else if !existing {
        fs::rename(stage.path(), target)?;
    }
    Ok(())
}

fn install_host(root: &Path, runtime: &Path, name: &str) -> Result<()> {
    let child = runtime.join(name);
    let binary = root.join("fxserver-rust.exe");
    if !child.try_exists()? || digest(&child)? != digest(&binary)? {
        let mut staged = tempfile::NamedTempFile::new_in(runtime)?;
        io::copy(&mut fs::File::open(binary)?, &mut staged)?;
        staged.persist(child)?;
    }
    Ok(())
}

fn escrow(root: &Path) -> Result<()> {
    let runtime = root.join("escrowRuntime");
    if !runtime.try_exists()? {
        println!("Preparing verified Cfx 38781 components for the Rust Asset Escrow host.");
        let archive = tempfile::tempdir_in(root)?;
        unpack(ARCHIVE_URL, ARCHIVE_HASH, archive.path())?;
        let stage = tempfile::tempdir_in(root)?;
        for item in fs::read_dir(archive.path())? {
            let item = item?;
            let name = item.file_name();
            if name == "citizen"
                || name == "components.json"
                || item
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            {
                fs::rename(item.path(), stage.path().join(name))?;
            }
        }
        fs::rename(stage.path(), &runtime)?;
    }
    ensure!(
        runtime.canonicalize()? == root.canonicalize()?.join("escrowRuntime"),
        "Invalid escrowRuntime directory"
    );
    install_host(root, &runtime, "fxserver-rust.exe")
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
        unpack(ARCHIVE_URL, ARCHIVE_HASH, stage.path())?;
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
    install_host(root, &runtime, "FXServer.exe")?;
    let data = root.join("txData");
    let config = data.join("default/config.json");
    if !config.try_exists()? {
        let settings = serde_json::json!({
            "version": 2,
            "server": {"dataPath":root, "autoStart":true, "onesync":"legacy"},
            "general": {"serverName":"FxServer-Rust"},
            "gameFeatures": {"menuEnabled":true}
        });
        install(&config, &serde_json::to_vec_pretty(&settings)?)?;
    }
    if let Err(error) = prepare_wmic() {
        println!(
            "WMIC setup did not complete. Starting txAdmin with limited process statistics. {error:#}"
        );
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
    let mode = env::args_os().nth(1);
    if mode.as_deref() == Some("wmic".as_ref()) {
        return prepare_wmic();
    }
    let root = env::current_dir()?;
    ensure!(
        root.join("fxserver-rust.exe").is_file(),
        "Run from the extracted release directory"
    );
    if mode.as_deref() == Some("dashboard-resources".as_ref()) {
        return dashboard_resources(&root.join("txRuntime"));
    }
    dictionary(&root).context("Failed to prepare the OneSync dictionary")?;
    resources(&root).context("Failed to install base resources")?;
    node_runtime(&root).context("Failed to prepare the portable Node runtime")?;
    if mode.as_deref() == Some("escrow".as_ref()) {
        return escrow(&root).context("Failed to prepare Asset Escrow");
    }
    if mode.as_deref() == Some("txadmin".as_ref()) {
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
    fn escrow_installs_and_refreshes_only_the_rust_host_in_an_existing_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("escrowRuntime");
        fs::create_dir(&runtime)?;
        fs::write(runtime.join("components.json"), b"keep")?;
        for bytes in [b"one", b"two", b"two"] {
            fs::write(root.join("fxserver-rust.exe"), bytes)?;
            escrow(root)?;
            assert_eq!(fs::read(runtime.join("fxserver-rust.exe"))?, bytes);
            assert_eq!(fs::read(runtime.join("components.json"))?, b"keep");
            assert!(!runtime.join("FXServer.exe").exists());
        }
        Ok(())
    }

    #[test]
    fn skips_download_for_an_existing_wmic_executable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("wmic.exe");
        fs::write(&path, b"existing")?;
        ensure_wmic(&path)?;
        assert_eq!(fs::read(path)?, b"existing");
        Ok(())
    }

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
