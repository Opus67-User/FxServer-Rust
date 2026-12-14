use crate::network::NetworkMode;
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use curl::easy::Easy;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const DICTIONARY: &str = "e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6";
const REVISION: &str = "bb4991a608977650e59c647961dcf39d7ea98599";
const BASE_HASH: &str = "5f1b6d1196577e1678255b98eb3701ce17acec6e11fb2730166cefebf7809b33";
const HOST_HASH: &str = "6fef8c145dfc190dbd5e7ec1d6c87921d45763afec8830276b69f98ea2ab0172";
const NODE_HASH: &str = "14c768f33959dd5678c37be4d8c31784f6821dedd3b7fe49831858d6d1345623";
const ARCHIVE_URL: &str = "https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z";
const ARCHIVE_HASH: &str = "f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624";
const WMIC_URL: &str =
    "https://download.microsoft.com/download/1f01d660-d821-49b3-b247-7bc2fe9f4561/wmic_dlc.zip";
const WMIC_HASH: &str = "6b968f0ae8fbb166e7bbf28544099cc002c03c9138de3e25b7c02dc2853b1009";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(path: &Path) -> Result<String> {
    file_digest(&mut fs::File::open(path)?)
}

fn file_digest(file: &mut fs::File) -> Result<String> {
    let mut sha = Sha256::new();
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
    let mut command = Command::new(PathBuf::from(windows).join("System32").join(name));
    command.env_remove("CFX_BENCH_LICENSE_KEY");
    Ok(command)
}

fn download(url: &str, path: &Path) -> Result<()> {
    ensure!(url.starts_with("https://"), "Setup downloads require HTTPS");
    let mut request = Easy::new();
    request.url(url)?;
    request.timeout(Duration::from_secs(300))?;
    request.follow_location(true)?;
    request.max_redirections(10)?;
    request.fail_on_error(true)?;
    let result = unsafe {
        curl_sys::curl_easy_setopt(
            request.raw(),
            curl_sys::CURLOPT_REDIR_PROTOCOLS,
            std::ffi::c_long::from(curl_sys::CURLPROTO_HTTPS),
        )
    };
    if result != curl_sys::CURLE_OK {
        return Err(curl::Error::new(result).into());
    }

    let mut retries = 0;
    loop {
        let mut file = fs::File::create(path)?;
        let mut write_error = None;
        let result = {
            let mut transfer = request.transfer();
            transfer.write_function(|bytes| match file.write_all(bytes) {
                Ok(()) => Ok(bytes.len()),
                Err(error) => {
                    write_error = Some(error);
                    Ok(0)
                }
            })?;
            transfer.perform()
        };
        if let Some(error) = write_error {
            return Err(error).with_context(|| format!("Cannot write {}", path.display()));
        }
        let status = request.response_code()?;
        let transient = matches!(status, 408 | 429 | 500 | 502..=504)
            || result.as_ref().is_err_and(|e| {
                e.is_operation_timedout()
                    || e.is_couldnt_connect()
                    || e.is_couldnt_resolve_host()
                    || e.is_partial_file()
                    || e.is_recv_error()
            });
        if retries == 2 || !transient {
            result.with_context(|| format!("Download failed for {url}"))?;
            ensure!(status == 200, "Download failed for {url} (HTTP {status})");
            return Ok(());
        }
        retries += 1;
        std::thread::sleep(Duration::from_secs(retries));
    }
}

fn unpack_runtime(target: &Path) -> Result<()> {
    let archive = tempfile::NamedTempFile::new()?.into_temp_path();
    download(ARCHIVE_URL, &archive)?;
    extract_runtime(&archive, ARCHIVE_HASH, target)
}

fn extract_runtime(archive: &Path, hash: &str, target: &Path) -> Result<()> {
    let mut file = fs::File::open(archive)?;
    ensure!(
        file_digest(&mut file)? == hash,
        "server.7z SHA-256 mismatch"
    );
    file.rewind()?;
    sevenz_rust2::decompress(file, target)
        .with_context(|| format!("Cannot extract server.7z into {}", target.display()))
}

fn unpack_zip(url: &str, hash: &str, target: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("download");
    download(url, &file)?;
    ensure!(digest(&file)? == hash, "Archive SHA-256 mismatch for {url}");
    extract_zip(&file, target)
}

fn extract_zip(file: &Path, target: &Path) -> Result<()> {
    let script = powershell_encoded(
        "$ErrorActionPreference = 'Stop'\n\
         Add-Type -AssemblyName System.IO.Compression.FileSystem\n\
         [IO.Compression.ZipFile]::ExtractToDirectory($env:FXSERVER_ZIP, $env:FXSERVER_STAGE)",
    );
    let status = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &script])
        .env_remove("PSModulePath")
        .env("FXSERVER_ZIP", file)
        .env("FXSERVER_STAGE", target)
        .status()
        .context("Cannot start Windows PowerShell to extract the base resources ZIP")?;
    ensure!(
        status.success(),
        "Cannot extract the base resources ZIP: {status}"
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
    crate::console::info!(
        "WMIC is missing. Windows may ask for administrator approval to install it."
    );
    let status = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &elevate])
        .status()
        .context("Cannot start the WMIC installer")?;
    ensure!(status.success(), "WMIC installation exited with {status}");
    ensure!(
        wmic.is_file(),
        "WMIC executable is still missing after installation"
    );
    crate::console::info!("WMIC is installed.");
    Ok(())
}

pub(crate) fn prepare_wmic() -> Result<()> {
    let command = system("wbem/wmic.exe")?;
    ensure_wmic(Path::new(command.get_program()))
}

pub(crate) fn install(path: &Path, bytes: &[u8]) -> Result<()> {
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
    unpack_zip(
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

fn copy_installed_node(source: &Path, target: &Path) -> bool {
    source.is_absolute()
        && source
            .metadata()
            .is_ok_and(|info| info.is_file() && info.len() == 99_791_176)
        && fs::copy(source, target).is_ok()
        && digest(target).is_ok_and(|hash| hash == NODE_HASH)
}

fn node_runtime(root: &Path) -> Result<()> {
    let node = root.join("node.exe");
    if !node.try_exists()? {
        let file = tempfile::NamedTempFile::new_in(root)?.into_temp_path();
        let copied = env::var_os("ProgramFiles").is_some_and(|dir| {
            copy_installed_node(&PathBuf::from(dir).join("nodejs/node.exe"), &file)
        });
        if !copied {
            download("https://nodejs.org/dist/v26.14.0/win-x64/node.exe", &file)?;
            ensure!(
                digest(&file)? == NODE_HASH,
                "Node download SHA-256 mismatch"
            );
        }
        file.persist_noclobber(&node)?;
    }
    ensure!(
        digest(&node)? == NODE_HASH,
        "Unexpected portable Node executable"
    );
    Ok(())
}

fn panel_assets(runtime: &Path, destination: &Path, installing: bool) -> Result<()> {
    let source = if installing {
        runtime.join("citizen/system_resources/monitor")
    } else {
        destination.join("nui/dashboard")
    }
    .canonicalize()?;
    ensure!(
        source.starts_with(runtime.canonicalize()?),
        "Invalid panel directory"
    );
    let mut sha = Sha256::new();
    let mut client = String::from("local assets = {\n");
    for file in include_str!("../../tools/portable/panel-files.txt").lines() {
        let path = source.join(file).canonicalize()?;
        ensure!(
            path.starts_with(&source) && path.metadata()?.len() <= 2 * 1024 * 1024,
            "Invalid panel asset {file}"
        );
        let bytes = fs::read(path)?;
        sha.update(file.as_bytes());
        sha.update([0]);
        sha.update(&bytes);
        sha.update([0]);
        if installing {
            install(&destination.join("nui/dashboard").join(file), &bytes)?;
        }
        let url = file
            .strip_prefix("panel/")
            .or_else(|| file.strip_prefix("web/public/"))
            .unwrap();
        client.push_str(&format!("    ['/{url}'] = 'nui/dashboard/{file}',\n"));
    }
    ensure!(
        hex(&sha.finalize()) == "bb05c0192f9c58b3d01e087b130bf67857918cf4e049c3059a70a2578520defb",
        "Unexpected txAdmin panel assets"
    );
    client.push_str("}\n");
    let original = destination
        .join("resource/menu/client/cl_webpipe.lua")
        .canonicalize()?;
    ensure!(
        original.starts_with(destination.canonicalize()?),
        "Invalid WebPipe source"
    );
    let original = fs::read_to_string(original)?;
    let marker = "    local id = pipeCallbackCounter";
    ensure!(original.contains(marker), "Unexpected WebPipe client");
    client.push_str(&original.replacen(
        marker,
        &format!(
            "{}\n{marker}",
            include_str!("../../tools/portable/monitor/assets.lua").replace("\r\n", "\n")
        ),
        1,
    ));
    let path = destination.join("webpipe.lua");
    if installing {
        install(&path, client.as_bytes())?;
    } else {
        ensure!(
            path.canonicalize()?
                .starts_with(destination.canonicalize()?)
                && path.metadata()?.len() == client.len() as u64
                && fs::read(path)? == client.as_bytes(),
            "Unexpected WebPipe client"
        );
    }
    Ok(())
}

pub(crate) fn dashboard_resources(runtime: &Path) -> Result<()> {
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
    let old_menu = existing
        && script_hash("fxmanifest.lua")?
            == "7129632eeb6de642ed0a17a431929f59130ad88c301841dc48ceaf930a581429";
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
    if old_menu {
        ensure!(
            script_hash("menu.lua")?
                == "c75a168ec1185069e846c31e196dd546fc203a5cd9f898306ed46d0068bc5d50"
                && matches!(
                    script_hash("server.lua")?.as_str(),
                    "87ca8c12c95346f493d43aa31bccef78a2cf7953f8362e9f9512fa957890d891"
                        | "ac5a9e5adf321372af59545159bb64934db177f3d2f5967548cfd03557ff0cc6"
                ),
            "Modified monitor scripts"
        );
    }
    let upgrade = upgrade || old_menu;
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
    let installing = !existing || upgrade;
    let staged = stage.path().join("monitor");
    panel_assets(
        runtime,
        if installing { &staged } else { &monitor },
        installing,
    )?;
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
    if upgrade {
        let replacement = stage.path().join("monitor");
        let backup = runtime.join(if old_menu {
            "monitor-before-panel"
        } else {
            "monitor-before-menu"
        });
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

#[cfg(any(test, fxserver_bundle))]
pub(crate) struct BundledFile {
    pub(crate) compressed: &'static [u8],
    pub(crate) size: &'static str,
    pub(crate) sha256: &'static str,
}

#[cfg(any(test, fxserver_bundle))]
impl BundledFile {
    pub(crate) fn decode(&self) -> Result<Vec<u8>> {
        let size = self.size.parse()?;
        let bytes = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(self.compressed, size)
            .map_err(|_| anyhow::anyhow!("Cannot decompress bundled file"))?;
        ensure!(
            bytes.len() == size && hex(&Sha256::digest(&bytes)) == self.sha256,
            "Bundled file failed integrity check"
        );
        Ok(bytes)
    }
}

pub(crate) trait Host {
    fn sha256(&self) -> String;
    fn into_bytes(self) -> Result<Vec<u8>>;
}

impl Host for Vec<u8> {
    fn sha256(&self) -> String {
        hex(&Sha256::digest(self))
    }

    fn into_bytes(self) -> Result<Vec<u8>> {
        Ok(self)
    }
}

#[cfg(any(test, fxserver_bundle))]
impl Host for &BundledFile {
    fn sha256(&self) -> String {
        self.sha256.to_owned()
    }

    fn into_bytes(self) -> Result<Vec<u8>> {
        self.decode().context("Cannot restore game host")
    }
}

fn install_host(host: impl Host, runtime: &Path, name: &str) -> Result<()> {
    let child = runtime.join(name);
    if !child.try_exists()? || digest(&child)? != host.sha256() {
        let mut staged = tempfile::NamedTempFile::new_in(runtime)?;
        staged.write_all(&host.into_bytes()?)?;
        staged.persist(child)?;
    }
    Ok(())
}

pub(crate) fn escrow(root: &Path, binary: impl Host) -> Result<()> {
    let runtime = root.join("escrowRuntime");
    if !runtime.try_exists()? {
        crate::console::info!(
            "Preparing verified Cfx 38781 components for the Rust Asset Escrow host."
        );
        let archive = tempfile::tempdir_in(root)?;
        unpack_runtime(archive.path())?;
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
    install_host(binary, &runtime, "fxserver-rust.exe")
}

fn setup_status(text: &str) {
    #[cfg(fxserver_bundle)]
    if crate::console::colors_enabled() {
        println!("  \x1b[96mFXSERVER\x1b[0m  /  \x1b[97m{text}\x1b[0m");
        return;
    }
    println!("  FXSERVER  /  {text}");
}

fn dashboard_base(root: &Path, runtime: &Path) -> Result<()> {
    if runtime.try_exists()? {
        return runtime_dependencies(root);
    }
    setup_status("Installing txAdmin and OneSync. This may take a minute...");
    std::thread::scope(|scope| {
        let archive = scope.spawn(|| -> Result<()> {
            let stage = tempfile::tempdir_in(root)?;
            unpack_runtime(stage.path())?;
            fs::rename(
                stage.path().join("FXServer.exe"),
                stage.path().join("txAdmin.exe"),
            )?;
            fs::rename(stage.path(), runtime)?;
            Ok(())
        });
        let installed = runtime_dependencies(root);
        archive
            .join()
            .map_err(|_| anyhow::anyhow!("Dashboard installer stopped"))??;
        installed
    })
}

pub(crate) fn network_setup(root: &Path, port: u16, reset: bool) -> Result<NetworkMode> {
    ensure!(
        port != 0 && port != 30120,
        "Choose a separate nonzero txAdmin port"
    );
    if !reset && let Some(mode) = NetworkMode::load(root)? {
        return Ok(mode);
    }
    let script = powershell_encoded(&format!(
        "$DashboardPort = {port}\n{}",
        include_str!("../../tools/portable/network-setup.ps1")
    ));
    let result = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &script])
        .current_dir(root)
        .status()
        .context("Cannot start network setup")?;
    let (mode, text) = match result.code() {
        Some(10) => (NetworkMode::Local, "local"),
        Some(11) => (NetworkMode::Online, "online"),
        Some(12) => (NetworkMode::OnlineWithDashboard, "online-txadmin"),
        Some(13) => anyhow::bail!("Network setup cancelled"),
        _ => anyhow::bail!("Network setup failed ({result})"),
    };
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    writeln!(file, "{text}")?;
    file.persist(root.join("network-mode.txt"))?;
    Ok(mode)
}

fn dashboard_command(
    root: &Path,
    runtime: &Path,
    port: u16,
    use_cfx: bool,
    mode: NetworkMode,
) -> Command {
    let mut command = if use_cfx {
        Command::new(runtime.join("txAdmin.exe"))
    } else {
        let mut monitor = Command::new(runtime.join("FXServer.exe"));
        monitor.arg("--txadmin-monitor");
        monitor
    };
    command
        .current_dir(runtime)
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("CFX_BENCH_LICENSE_KEY")
        .env("TXHOST_DATA_PATH", root.join("txData"))
        .env_remove("TXHOST_INTERFACE")
        .env_remove("FXSERVER_PRIVATE_PANEL")
        .env("TXHOST_TXA_PORT", port.to_string());
    if mode != NetworkMode::OnlineWithDashboard {
        command.env("TXHOST_INTERFACE", "127.0.0.1");
        if !use_cfx {
            command.env("FXSERVER_PRIVATE_PANEL", "1");
        }
    }
    command
}

pub(crate) fn dashboard(root: &Path, binary: impl Host, port: u16, use_cfx: bool) -> Result<()> {
    ensure!(port > 0, "Invalid txAdmin port");
    let mode = network_setup(root, port, false)?;
    let runtime = root.join("txRuntime");
    dashboard_base(root, &runtime)?;
    ensure!(
        runtime.canonicalize()? == root.canonicalize()?.join("txRuntime"),
        "Invalid txRuntime directory"
    );
    ensure!(
        digest(&runtime.join("txAdmin.exe"))? == HOST_HASH,
        "Unexpected txAdmin host executable"
    );
    dashboard_resources(&runtime).context("Failed to prepare dashboard resources")?;
    install_host(binary, &runtime, "FXServer.exe")?;
    #[cfg(not(fxserver_bundle))]
    if use_cfx && let Err(error) = prepare_wmic() {
        crate::console::info!(
            "WMIC setup did not complete. Starting txAdmin with limited process statistics. {error:#}"
        );
    }
    setup_status("Starting txAdmin...");
    let status = dashboard_command(root, &runtime, port, use_cfx, mode)
        .status()
        .context("Failed to start txAdmin")?;
    ensure!(status.success(), "txAdmin exited with {status}");
    Ok(())
}

fn runtime_dependencies(root: &Path) -> Result<()> {
    dictionary(root).context("Failed to prepare the OneSync dictionary")?;
    node_runtime(root).context("Failed to prepare the portable Node runtime")
}

pub(crate) fn base(root: &Path) -> Result<()> {
    runtime_dependencies(root)?;
    resources(root).context("Failed to install base resources")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_rejects_non_https_downloads_before_writing() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("download");
        for url in ["http://localhost", "file:///test"] {
            assert!(download(url, &path).is_err());
            assert!(!path.exists());
        }
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn extracts_zip_with_windows_powershell_and_literal_paths() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("base [data].zip");
        let stage = temp.path().join("server's [files]");
        fs::create_dir(&stage)?;
        fs::write(
            &archive,
            STANDARD.decode(concat!(
                "UEsDBBQAAAAIAAAAIQB6i4jnDQAAAAsAAAAaAAAAcmVzb3VyY2VzL1tzeXN0ZW1dL21hcC5sdWErSi0p",
                "LcpTKCkqTQUAUEsBAhQAFAAAAAgAAAAhAHqLiOcNAAAACwAAABoAAAAAAAAAAAAAAIABAAAAAHJlc291",
                "cmNlcy9bc3lzdGVtXS9tYXAubHVhUEsFBgAAAAABAAEASAAAAEUAAAAAAA=="
            ))?,
        )?;
        extract_zip(&archive, &stage)?;
        assert_eq!(
            fs::read(stage.join("resources/[system]/map.lua"))?,
            b"return true"
        );
        Ok(())
    }

    #[test]
    fn extracts_verified_solid_lzma2_bcj_runtime_without_windows_tar() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("download");
        let stage = temp.path().join("server files");
        let bytes = STANDARD.decode(concat!(
            "N3q8ryccAARESVETsAAAAAAAAAAhAAAAAAAAALlom/TgIAYAN10AORlKzbZp7lJAwvfOXZ517bcobCBV",
            "Zgsq4v/BziCQccZfj5ImD2dC5ZBJfid8ntfiUvl1kN5TAAAAAIEzB64P0ePZhKCKabC54T1dE4nG+Low",
            "C1NdBHE9eUnVKLV8foNt7e9vGHkwpyezBSFUEh4tNlo2p0locnyLu292OPHH/V3F/g9KSKqX25XjA0WI",
            "1kESS4gJmleYIZljwzx5JUMTZf6yqWF7qvYHABcGPwEJcQAHCwEAASMDAQEFXQAQAAAMgJIKAWler1wAAA=="
        ))?;
        fs::write(&archive, &bytes)?;
        let error = extract_runtime(&archive, ARCHIVE_HASH, &stage).unwrap_err();
        assert!(error.to_string().contains("SHA-256 mismatch"));
        assert!(!stage.exists());
        extract_runtime(&archive, &hex(&Sha256::digest(&bytes)), &stage)?;
        assert_eq!(fs::read(stage.join("monitor.txt"))?, b"monitor");
        assert_eq!(
            fs::read(stage.join("citizen/resource.txt"))?,
            b"resource".repeat(1024)
        );
        Ok(())
    }

    #[test]
    fn both_dashboard_hosts_keep_the_profile_port_and_loopback_binding() {
        let root = Path::new("Server Folder");
        let runtime = root.join("txRuntime");
        for use_cfx in [false, true] {
            let command = dashboard_command(root, &runtime, 40123, use_cfx, NetworkMode::Local);
            assert_eq!(command.get_current_dir(), Some(runtime.as_path()));
            let env: std::collections::HashMap<_, _> = command.get_envs().collect();
            let setting = |name: &str| env[std::ffi::OsStr::new(name)];
            assert_eq!(setting("TXHOST_INTERFACE"), Some("127.0.0.1".as_ref()));
            assert_eq!(setting("TXHOST_TXA_PORT"), Some("40123".as_ref()));
            assert_eq!(
                setting("TXHOST_DATA_PATH"),
                Some(root.join("txData").as_os_str())
            );
            for name in ["CFX_BENCH_LICENSE_KEY", "NODE_OPTIONS", "NODE_PATH"] {
                assert!(setting(name).is_none());
            }
            if use_cfx {
                assert_eq!(command.get_program(), runtime.join("txAdmin.exe"));
                assert_eq!(command.get_args().len(), 0);
            } else {
                assert_eq!(command.get_program(), runtime.join("FXServer.exe"));
                assert!(command.get_args().eq(["--txadmin-monitor"]));
            }
        }
    }

    #[test]
    fn dashboard_exposure_requires_a_separate_choice() -> Result<()> {
        let root = tempfile::tempdir()?;
        let root = root.path();
        for (text, mode) in [
            ("local", NetworkMode::Local),
            ("online", NetworkMode::Online),
            ("online-txadmin", NetworkMode::OnlineWithDashboard),
        ] {
            fs::write(root.join("network-mode.txt"), text)?;
            assert_eq!(network_setup(root, 40120, false)?, mode);
            let command = dashboard_command(root, root, 40120, false, mode);
            let env: std::collections::HashMap<_, _> = command.get_envs().collect();
            let open = mode == NetworkMode::OnlineWithDashboard;
            assert_eq!(
                env[std::ffi::OsStr::new("TXHOST_INTERFACE")].is_none(),
                open
            );
            assert_eq!(
                env[std::ffi::OsStr::new("FXSERVER_PRIVATE_PANEL")].is_none(),
                open
            );
        }
        fs::write(root.join("network-mode.txt"), "invalid")?;
        assert!(network_setup(root, 40120, false).is_err());
        Ok(())
    }

    #[test]
    fn installed_node_must_match_the_pinned_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("node.exe");
        let target = dir.path().join("stage");
        fs::write(&source, b"other version")?;
        assert!(!copy_installed_node(&source, &target));
        assert!(!target.exists());
        assert!(node_runtime(dir.path()).is_err());
        assert_eq!(fs::read(source)?, b"other version");
        Ok(())
    }

    #[test]
    fn corrupt_host_does_not_replace_an_existing_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let child = dir.path().join("host.exe");
        fs::write(&child, b"old")?;
        let file = BundledFile {
            compressed: b"invalid",
            size: "3",
            sha256: "invalid",
        };
        assert!(install_host(&file, dir.path(), "host.exe").is_err());
        assert_eq!(fs::read(child)?, b"old");
        Ok(())
    }

    #[test]
    fn escrow_installs_and_refreshes_only_the_rust_host_in_an_existing_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("escrowRuntime");
        fs::create_dir(&runtime)?;
        fs::write(runtime.join("components.json"), b"keep")?;
        for bytes in [b"one", b"two", b"two"] {
            escrow(root, bytes.to_vec())?;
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
