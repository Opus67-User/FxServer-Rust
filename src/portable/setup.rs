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
    time::{Duration, Instant},
};

const DICTIONARY: &str = "e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6";
const REVISION: &str = "bb4991a608977650e59c647961dcf39d7ea98599";
const BASE_HASH: &str = "5f1b6d1196577e1678255b98eb3701ce17acec6e11fb2730166cefebf7809b33";
const PREVIOUS_HOST_HASH: &str = "6fef8c145dfc190dbd5e7ec1d6c87921d45763afec8830276b69f98ea2ab0172";
const PREVIOUS_INSTANCE_HASH: &str =
    "3d17937edf8eaa4228017867495551b5b22492eedc3668459002c2962dc5107a";
const HOST_HASH: &str = "ad94a6f4315a0f8cac07ed0e8454f848f1c91e5f5509d25d16f6734dc141c440";
const NODE_HASH: &str = "14c768f33959dd5678c37be4d8c31784f6821dedd3b7fe49831858d6d1345623";
const ARCHIVE_URL: &str =
    "https://cfx-downloads.akamaized.net/prod/01a260ac-f333-769c-9376-ad0c8e680179/server.7z";
const ARCHIVE_HASH: &str = "871075af90455c0ac78ae1af7b77e68c49d58f57616d52270c2e0c7ea9ab5406";
const WMIC_URL: &str =
    "https://download.microsoft.com/download/1f01d660-d821-49b3-b247-7bc2fe9f4561/wmic_dlc.zip";
const WMIC_HASH: &str = "6b968f0ae8fbb166e7bbf28544099cc002c03c9138de3e25b7c02dc2853b1009";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct Progress<'a> {
    label: &'a str,
    started: Instant,
    last: Instant,
    offset: u64,
    bytes: u64,
}

impl<'a> Progress<'a> {
    fn new(label: &'a str, offset: u64) -> Self {
        let started = Instant::now();
        Self {
            label,
            started,
            last: started,
            offset,
            bytes: 0,
        }
    }

    fn line(&self, total: Option<u64>) -> String {
        let done = self.offset + self.bytes;
        let elapsed = self.started.elapsed().as_secs_f64();
        let rate = self.bytes as f64 / 1048576.0 / elapsed.max(0.001);
        let percent = total
            .filter(|n| *n > 0)
            .map(|n| format!("  {:.0}%", 100.0 * done as f64 / n as f64))
            .unwrap_or_default();
        format!(
            "[>>] {}  {done} bytes{percent}  {rate:.2} MiB/s  {elapsed:.4}s",
            self.label
        )
    }

    fn advance(&mut self, size: usize, total: Option<u64>) {
        self.bytes += size as u64;
        if self.last.elapsed() >= Duration::from_secs(1) {
            self.report(total);
            self.last = Instant::now();
        }
    }

    fn report(&self, total: Option<u64>) {
        setup_status(&self.line(total));
    }
}

fn digest(path: &Path, name: &str) -> Result<String> {
    file_digest(&mut fs::File::open(path)?, name)
}

fn file_digest(file: &mut fs::File, name: &str) -> Result<String> {
    let mut sha = Sha256::new();
    let mut buffer = [0; 65536];
    let label = format!("Verify {name}");
    let mut progress = Progress::new(&label, 0);
    let total = file.metadata().ok().map(|m| m.len());
    loop {
        let size = file.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        sha.update(&buffer[..size]);
        progress.advance(size, total);
    }
    progress.report(total);
    Ok(hex(&sha.finalize()))
}

fn system(name: &str) -> Result<Command> {
    let windows = env::var_os("SystemRoot").context("Missing Windows SystemRoot")?;
    let mut command = Command::new(PathBuf::from(windows).join("System32").join(name));
    command.env_remove("CFX_BENCH_LICENSE_KEY");
    Ok(command)
}

fn phase<T>(name: &str, action: impl FnOnce() -> Result<T>) -> Result<T> {
    let start = Instant::now();
    setup_status(&format!("[..] {name}"));
    let result = action();
    let state = if result.is_ok() { "OK" } else { "FAIL" };
    setup_status(&format!(
        "[{state}] {name}  {:.4}s",
        start.elapsed().as_secs_f64()
    ));
    result
}

#[derive(Default)]
struct Headers {
    status: u16,
    etag: Option<String>,
    range: Option<String>,
    length: Option<u64>,
}

impl Headers {
    fn line(&mut self, line: &[u8]) {
        let Ok(line) = std::str::from_utf8(line) else {
            return;
        };
        if line.starts_with("HTTP/") {
            *self = Self::default();
            self.status = line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse().ok())
                .unwrap_or_default();
        } else if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("etag") {
                self.etag = value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .filter(|v| v.bytes().all(|b| b.is_ascii_graphic() && b != b'"'))
                    .map(|_| value.to_owned());
            } else if name.eq_ignore_ascii_case("content-range") {
                self.range = Some(value.to_owned());
            } else if name.eq_ignore_ascii_case("content-length") {
                self.length = value.parse().ok();
            }
        }
    }

    fn resumed_length(&self, offset: u64, validator: &str) -> Option<u64> {
        if self.status != 206 || self.etag.as_deref() != Some(validator) {
            return None;
        }
        let (span, total) = self
            .range
            .as_ref()?
            .strip_prefix("bytes ")?
            .split_once('/')?;
        let total: u64 = total.parse().ok()?;
        (total > offset
            && span == format!("{offset}-{}", total - 1)
            && self.length.is_none_or(|length| length == total - offset))
        .then_some(total)
    }
}

fn download(url: &str, path: &Path) -> Result<()> {
    ensure!(url.starts_with("https://"), "Setup downloads require HTTPS");
    let name = match url {
        ARCHIVE_URL => "Cfx runtime",
        WMIC_URL => "WMIC",
        _ if url.ends_with("node.exe") => "Node.js",
        _ if url.ends_with(".h") => "OneSync dictionary",
        _ => "Base resources",
    };
    phase(&format!("Download {name}"), || transfer(url, path, name))
}

fn transfer(url: &str, path: &Path, name: &str) -> Result<()> {
    let mut resume: Option<(u64, String)> = None;
    for attempt in 0..3 {
        if attempt > 0 {
            setup_status(&format!("[..] {name} retry {}/2", attempt));
            std::thread::sleep(Duration::from_secs(attempt));
        }
        let mut request = Easy::new();
        request
            .url(url)
            .map_err(|_| anyhow::anyhow!("Invalid {name} download address"))?;
        #[cfg(test)]
        if url.starts_with("http://127.0.0.1:") {
            request.proxy("")?;
        }
        request.timeout(Duration::from_secs(300))?;
        request.connect_timeout(Duration::from_secs(15))?;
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
        let offset = resume.as_ref().map_or(0, |r| r.0);
        if let Some((_, tag)) = &resume {
            request.range(&format!("{offset}-"))?;
            let mut list = curl::easy::List::new();
            list.append(&format!("If-Range: {tag}"))?;
            request.http_headers(list)?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(path)?;
        file.seek(std::io::SeekFrom::Start(offset))?;
        let headers = std::cell::RefCell::new(Headers::default());
        let mut progress = Progress::new(name, offset);
        let mut error = None;
        let mut invalid = false;
        let result = {
            let mut t = request.transfer();
            t.header_function(|line| {
                headers.borrow_mut().line(line);
                true
            })?;
            t.write_function(|bytes| {
                let h = headers.borrow();
                let total = if h.status == 200 {
                    if progress.offset != 0 {
                        if let Err(e) = file.set_len(0).and_then(|()| file.rewind()) {
                            error = Some(e);
                            return Ok(0);
                        }
                        setup_status(&format!("[..] {name} restarting from byte 0"));
                        progress.offset = 0;
                    }
                    h.length
                } else if let Some((_, tag)) = &resume {
                    let Some(total) = h.resumed_length(offset, tag) else {
                        invalid = true;
                        return Ok(0);
                    };
                    Some(total)
                } else {
                    return Ok(0);
                };
                if let Err(e) = file.write_all(bytes) {
                    error = Some(e);
                    return Ok(0);
                }
                progress.advance(bytes.len(), total);
                Ok(bytes.len())
            })?;
            t.perform()
        };
        setup_status(&format!(
            "[>>] {name} attempt={} written_bytes={} offset={} elapsed_ms={}",
            attempt + 1,
            progress.bytes,
            progress.offset,
            progress.started.elapsed().as_millis()
        ));
        if let Some(e) = error {
            return Err(e.into());
        }
        let status = request.response_code()?;
        let h = headers.into_inner();
        let done = progress.offset + progress.bytes;
        let total = if status == 200 {
            h.length
        } else {
            resume
                .as_ref()
                .and_then(|(_, tag)| h.resumed_length(offset, tag))
        };
        progress.report(total);
        if result.is_ok()
            && ((status == 200 && progress.offset == 0 && total.is_none_or(|n| n == done))
                || (status == 206 && total == Some(done)))
        {
            return Ok(());
        }
        let transient = invalid
            || (status == 206 && offset != 0)
            || matches!(status, 408 | 416 | 429 | 500 | 502..=504)
            || result.as_ref().is_err_and(|e| {
                e.is_operation_timedout()
                    || e.is_couldnt_connect()
                    || e.is_couldnt_resolve_host()
                    || e.is_partial_file()
                    || e.is_recv_error()
            });
        if !transient || attempt == 2 {
            if let Err(e) = result {
                anyhow::bail!("{name} transfer failed (HTTP {status}, curl {})", e.code());
            }
            anyhow::bail!("{name} download failed (HTTP {status})")
        }
        resume = if !invalid && progress.bytes > 0 && total.is_none_or(|n| done < n) {
            h.etag.map(|tag| (done, tag))
        } else {
            None
        };
    }
    unreachable!()
}

fn unpack_runtime(target: &Path) -> Result<()> {
    unpack_cached_runtime(target, ARCHIVE_HASH, 256 * 1024 * 1024, |path| {
        download(ARCHIVE_URL, path)
    })
}

fn unpack_cached_runtime(
    target: &Path,
    expected: &str,
    limit: u64,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = target.parent().context("Missing runtime parent")?;
    let cache = parent.join(".fxserver-runtime.7z");
    if let Ok(mut file) = fs::File::open(&cache)
        && file.metadata().is_ok_and(|info| info.len() <= limit)
        && phase("Verify cached runtime", || {
            file_digest(&mut file, "cached runtime")
        })
        .is_ok_and(|hash| hash == expected)
    {
        return extract_verified(file, target);
    }
    let archive = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
    fetch(&archive)?;
    let mut file = fs::File::open(&archive)?;
    ensure!(
        phase("Verify Cfx runtime", || file_digest(
            &mut file,
            "Cfx runtime"
        ))? == expected,
        "server.7z SHA-256 mismatch"
    );
    let size = file.metadata()?.len();
    let result = extract_verified(file, target);
    if size <= limit && archive.persist(&cache).is_err() {
        setup_status("Could not cache the verified runtime archive");
    }
    result
}

struct ExtractReader<'a, 'b> {
    reader: &'a mut dyn Read,
    progress: &'a mut Progress<'b>,
}

impl Read for ExtractReader<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.reader.read(buf)?;
        self.progress.advance(count, None);
        Ok(count)
    }
}

fn extract_verified(mut file: fs::File, target: &Path) -> Result<()> {
    file.rewind()?;
    phase("Extract Cfx runtime", || {
        extract_blocks(&mut file, target)
            .with_context(|| format!("Cannot extract server.7z into {}", target.display()))
    })
}

fn extract_blocks(file: &mut fs::File, target: &Path) -> Result<()> {
    use sevenz_rust2::{Archive, Password, default_entry_extract_fn, safe_join};
    let password = Password::empty();
    let archive = Archive::read(file, &password)?;
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    fs::create_dir_all(target)?;
    for (entry, block) in archive
        .files
        .iter()
        .zip(&archive.stream_map.file_block_index)
    {
        if block.is_none() {
            let path = safe_join(target, entry.name())?;
            default_entry_extract_fn(entry, &mut std::io::empty(), &path)?;
        }
    }
    if threads >= 2 && archive.blocks.len() == 2 && archive.pack_sizes().len() == 2 {
        let length =
            sevenz_rust2::SIGNATURE_HEADER_SIZE + archive.pack_pos() + archive.pack_sizes()[0];
        let mut first = Vec::new();
        file.rewind()?;
        file.take(length).read_to_end(&mut first)?;
        parallel_setup(
            "Cfx block",
            || extract_block(&archive, 0, std::io::Cursor::new(first), 1, target),
            || extract_block(&archive, 1, file, (threads - 1) as u32, target),
        )
    } else {
        for index in 0..archive.blocks.len() {
            extract_block(&archive, index, &mut *file, threads as u32, target)?;
        }
        Ok(())
    }
}

fn extract_block(
    archive: &sevenz_rust2::Archive,
    index: usize,
    mut source: impl Read + Seek,
    workers: u32,
    target: &Path,
) -> Result<()> {
    use sevenz_rust2::{BlockDecoder, Password, default_entry_extract_fn, safe_join};
    let password = Password::empty();
    let label = format!("Extract Cfx block {}", index + 1);
    let mut progress = Progress::new(&label, 0);
    let decoder = BlockDecoder::new(workers, index, archive, &password, &mut source);
    decoder.for_each_entries(&mut |entry, reader| {
        let path = safe_join(target, entry.name())?;
        let mut reader = ExtractReader {
            reader,
            progress: &mut progress,
        };
        default_entry_extract_fn(entry, &mut reader, &path)
    })?;
    progress.report(None);
    Ok(())
}

fn unpack_zip(url: &str, hash: &str, target: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("download");
    download(url, &file)?;
    ensure!(
        digest(&file, "base resources")? == hash,
        "Base resources SHA-256 mismatch"
    );
    phase("Extract base resources", || extract_zip(&file, target))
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
        digest(&archive, "WMIC")? == WMIC_HASH,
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
            digest(&target, "OneSync dictionary")? == DICTIONARY,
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
    let bytes = phase("Verify downloaded OneSync dictionary", || {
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
        Ok(bytes)
    })?;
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

fn node_runtime(root: &Path) -> Result<()> {
    let source = env::var_os("ProgramFiles").map(|dir| PathBuf::from(dir).join("nodejs/node.exe"));
    install_node(root, source.as_deref(), 99_791_176, NODE_HASH, |file| {
        download("https://nodejs.org/dist/v26.14.0/win-x64/node.exe", file)
    })
}

fn install_node(
    root: &Path,
    source: Option<&Path>,
    size: u64,
    hash: &str,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let node = root.join("node.exe");
    if node.try_exists()? {
        ensure!(
            digest(&node, "installed Node.js")? == hash,
            "Unexpected portable Node executable"
        );
        return Ok(());
    }
    let file = tempfile::NamedTempFile::new_in(root)?.into_temp_path();
    let verified_copy = source.is_some_and(|source| {
        source.is_absolute()
            && source
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == size)
            && fs::copy(source, &file).is_ok()
            && digest(&file, "local Node.js").is_ok_and(|actual| actual == hash)
    });
    if !verified_copy {
        fetch(&file)?;
        ensure!(
            digest(&file, "downloaded Node.js")? == hash,
            "Node download SHA-256 mismatch"
        );
    }
    file.persist_noclobber(&node)?;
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
        hex(&sha.finalize()) == "1935caf47996b47a66e822fe29a17e09c49271b2e2eef2c1305bcaf2db5e480f",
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

fn upgrade_monitor_script(path: &Path, backup: &Path, data: &[u8], expected: &str) -> Result<()> {
    let original = fs::read(path)?;
    ensure!(
        hex(&Sha256::digest(
            std::str::from_utf8(&original)?.replace("\r\n", "\n")
        )) == expected,
        "Unexpected dashboard resource {}",
        path.display()
    );
    let mut staged =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing monitor directory")?)?;
    staged.write_all(data)?;
    if backup.try_exists()? {
        let metadata = backup.symlink_metadata()?;
        ensure!(
            metadata.is_file()
                && backup.canonicalize()? == backup
                && metadata.len() == original.len() as u64
                && fs::read(backup)? == original,
            "Conflicting monitor backup {}",
            backup.display()
        );
    } else {
        install(backup, &original)?;
    }
    staged.persist(path)?;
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
    const SHA256: &str = "764d90ad2ce7268b10364c303158ae3f377e25f598368f8a80a281d792f8f6dc";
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
        hex(&sha.finalize()) == "a79a6ec00f4ca0df8433450b98851746a2458407c9282a5ef39723c287b9d0e6",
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
            "menu.lua",
            include_bytes!("../../tools/portable/monitor/menu.lua").as_slice(),
        ),
        (
            "server.lua",
            include_bytes!("../../tools/portable/monitor/server.lua").as_slice(),
        ),
    ] {
        if existing && !upgrade {
            let hash = script_hash(name)?;
            if hash
                != hex(&Sha256::digest(
                    std::str::from_utf8(data)?.replace("\r\n", "\n"),
                ))
            {
                let path = monitor.join(name);
                ensure!(
                    path.canonicalize()? == path,
                    "Unexpected dashboard resource {name}"
                );
                const PREVIOUS_MENU: &str =
                    "fb61f857e71698725f5e2fdb93b84d32f776f06168ea7db9d3d338afb899dd73";
                let (backup, expected) = match name {
                    "server.lua" => (
                        "monitor-before-beta4.lua",
                        "1f8a1a0f4d53f2b9509446154f2905c2ea024e9002d0ec6650c17a72e68f6e95",
                    ),
                    "menu.lua" if hash == PREVIOUS_MENU => {
                        ("menu-before-join-lookup.lua", PREVIOUS_MENU)
                    }
                    "menu.lua" => (
                        "menu-before-latent.lua",
                        "2b0dfccda15f7004a63dad94102eb2eae8aea86bb2943313de6cef0e57012d60",
                    ),
                    _ => anyhow::bail!("Unexpected dashboard resource {name}"),
                };
                upgrade_monitor_script(
                    &path,
                    &runtime.canonicalize()?.join(backup),
                    data,
                    expected,
                )?;
            }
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
    if !child.try_exists()? || digest(&child, "game host")? != host.sha256() {
        let mut staged = tempfile::NamedTempFile::new_in(runtime)?;
        staged.write_all(&host.into_bytes()?)?;
        staged.persist(child)?;
    }
    Ok(())
}

fn publish_runtime(stage: &Path, runtime: &Path, upgrade: bool) -> Result<()> {
    if !upgrade {
        fs::rename(stage, runtime)?;
        return Ok(());
    }
    let backup = runtime.with_extension("38781");
    ensure!(
        !backup.try_exists()?,
        "Runtime backup already exists at {}",
        backup.display()
    );
    fs::rename(runtime, &backup).context("Stop the server and txAdmin before upgrading")?;
    if let Err(error) = fs::rename(stage, runtime) {
        fs::rename(&backup, runtime)
            .with_context(|| format!("Restore the previous runtime from {}", backup.display()))?;
        return Err(error.into());
    }
    setup_status(&format!(
        "Saved Windows 38781 runtime at {}",
        backup.display()
    ));
    Ok(())
}

pub(crate) fn escrow(root: &Path, binary: impl Host) -> Result<()> {
    let runtime = root.join("escrowRuntime");
    let existing = runtime.try_exists()?;
    if existing {
        ensure!(
            runtime.canonicalize()? == root.canonicalize()?.join("escrowRuntime"),
            "Invalid escrowRuntime directory"
        );
    }
    let instance = runtime.join("citizen-server-instance.dll");
    let upgrade = existing
        && instance.is_file()
        && digest(&instance, "Escrow instance")? == PREVIOUS_INSTANCE_HASH;
    if !existing || upgrade {
        crate::console::info!(
            "Preparing verified Cfx 38790 components for the Rust Asset Escrow host."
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
        publish_runtime(stage.path(), &runtime, upgrade)?;
    }
    ensure!(
        runtime.canonicalize()? == root.canonicalize()?.join("escrowRuntime"),
        "Invalid escrowRuntime directory"
    );
    phase("Escrow host", || {
        install_host(binary, &runtime, "fxserver-rust.exe")
    })
}

fn setup_status(text: &str) {
    #[cfg(fxserver_bundle)]
    if crate::console::colors_enabled() {
        println!("  \x1b[96mFXSERVER\x1b[0m  /  \x1b[97m{text}\x1b[0m");
        return;
    }
    println!("  FXSERVER  /  {text}");
}

fn dashboard_base(
    root: &Path,
    runtime: &Path,
    host_hash: &str,
    unpack: impl FnOnce(&Path) -> Result<()> + Send,
    dependencies: impl FnOnce() -> Result<()>,
    prepare: impl FnOnce(&Path) -> Result<()> + Send,
) -> Result<()> {
    let installed_hash = || -> Result<String> {
        ensure!(
            runtime.is_dir() && runtime.canonicalize()? == root.canonicalize()?.join("txRuntime"),
            "Invalid txRuntime directory"
        );
        digest(&runtime.join("txAdmin.exe"), "txAdmin host")
    };
    let upgrade = runtime.try_exists()?;
    if upgrade {
        let current = installed_hash()?;
        if current == host_hash {
            dependencies()?;
            ensure!(
                installed_hash()? == host_hash,
                "Unexpected txAdmin host executable"
            );
            return prepare(runtime);
        }
        ensure!(
            current == PREVIOUS_HOST_HASH,
            "Unexpected txAdmin host executable"
        );
    }
    let stage = tempfile::tempdir_in(root)?;
    parallel_setup(
        "Dashboard",
        || {
            unpack(stage.path())?;
            let host = stage.path().join("FXServer.exe");
            ensure!(
                digest(&host, "txAdmin host")? == host_hash,
                "Unexpected txAdmin host executable"
            );
            fs::rename(host, stage.path().join("txAdmin.exe"))?;
            prepare(stage.path())
        },
        dependencies,
    )?;
    if upgrade {
        ensure!(
            installed_hash()? == PREVIOUS_HOST_HASH,
            "txAdmin host changed during setup"
        );
    }
    publish_runtime(stage.path(), runtime, upgrade)?;
    ensure!(
        installed_hash()? == host_hash,
        "Unexpected txAdmin host executable"
    );
    Ok(())
}

fn parallel_setup(
    name: &str,
    worker: impl FnOnce() -> Result<()> + Send,
    foreground: impl FnOnce() -> Result<()>,
) -> Result<()> {
    std::thread::scope(|scope| {
        let handle = scope.spawn(worker);
        let foreground = foreground();
        let background = handle
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("{name} installer stopped")));
        combine_results(background, foreground)
    })
}

fn combine_results(background: Result<()>, foreground: Result<()>) -> Result<()> {
    match (background, foreground) {
        (Err(first), Err(second)) => anyhow::bail!("{first:#}\n{second:#}"),
        (first, second) => first.and(second),
    }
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

fn prepare_dashboard(runtime: &Path, binary: impl Host) -> Result<()> {
    phase("Dashboard resources", || dashboard_resources(runtime))?;
    phase("Game host", || {
        install_host(binary, runtime, "FXServer.exe")
    })
}

pub(crate) fn dashboard(
    root: &Path,
    binary: impl Host + Send,
    port: u16,
    use_cfx: bool,
) -> Result<()> {
    ensure!(port > 0, "Invalid txAdmin port");
    let mode = network_setup(root, port, false)?;
    let started = Instant::now();
    setup_status("FXSERVER-RUST  |  txAdmin setup");
    let runtime = root.join("txRuntime");
    let paired = match env::var("FXSERVER_SETUP_WORKERS") {
        Ok(value) if value == "2" => true,
        Ok(value) if value == "3" => false,
        Err(env::VarError::NotPresent) => false,
        _ => anyhow::bail!("FXSERVER_SETUP_WORKERS must be 2 or 3"),
    };
    setup_status(if paired {
        "[..] Dashboard worker limit 2"
    } else {
        "[..] Dashboard worker limit 3"
    });
    dashboard_base(
        root,
        &runtime,
        HOST_HASH,
        unpack_runtime,
        || runtime_dependencies(root, paired),
        |path| prepare_dashboard(path, binary),
    )?;
    #[cfg(not(fxserver_bundle))]
    if use_cfx && let Err(error) = prepare_wmic() {
        crate::console::info!(
            "WMIC setup did not complete. Starting txAdmin with limited process statistics. {error:#}"
        );
    }
    setup_status(&format!(
        "[OK] Setup complete in {:.2}s  |  Starting txAdmin...",
        started.elapsed().as_secs_f64()
    ));
    let status = dashboard_command(root, &runtime, port, use_cfx, mode)
        .status()
        .context("Failed to start txAdmin")?;
    ensure!(status.success(), "txAdmin exited with {status}");
    Ok(())
}

fn runtime_dependencies(root: &Path, paired: bool) -> Result<()> {
    install_dependencies(paired, || dictionary(root), || node_runtime(root))
}

fn install_dependencies(
    paired: bool,
    dictionary: impl FnOnce() -> Result<()> + Send,
    node: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let dictionary = || phase("OneSync dictionary", dictionary);
    let node = || phase("Node.js runtime", node);
    if paired {
        combine_results(dictionary(), node())
    } else {
        parallel_setup("Dictionary", dictionary, node)
    }
}

pub(crate) fn base(root: &Path) -> Result<()> {
    let started = Instant::now();
    setup_status("FXSERVER-RUST  |  Standalone setup");
    runtime_dependencies(root, false)?;
    phase("Base resources", || resources(root))?;
    setup_status(&format!(
        "[OK] Setup complete in {:.2}s",
        started.elapsed().as_secs_f64()
    ));
    Ok(())
}

#[cfg(test)]
#[path = "dashboard_probe.rs"]
mod dashboard_probe;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_dependencies_share_the_calling_thread_and_report_both_failures() {
        let caller = std::thread::current().id();
        let error = install_dependencies(
            true,
            || {
                assert_eq!(std::thread::current().id(), caller);
                anyhow::bail!("dictionary failure")
            },
            || {
                assert_eq!(std::thread::current().id(), caller);
                anyhow::bail!("node failure")
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "dictionary failure\nnode failure");
    }

    #[test]
    fn runtime_upgrade_preserves_the_previous_tree_and_refuses_backup_conflicts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("txRuntime");
        let backup = root.join("txRuntime.38781");
        let stage = root.join("new");
        fs::create_dir(&runtime)?;
        fs::write(runtime.join("custom.lua"), b"keep")?;
        fs::write(root.join("server.cfg"), b"config")?;
        fs::create_dir(root.join("txData"))?;
        fs::write(root.join("txData/profile"), b"profile")?;
        assert!(publish_runtime(&stage, &runtime, true).is_err());
        assert_eq!(fs::read(runtime.join("custom.lua"))?, b"keep");
        fs::create_dir(&stage)?;
        fs::write(stage.join("txAdmin.exe"), b"new")?;
        fs::create_dir(&backup)?;
        assert!(publish_runtime(&stage, &runtime, true).is_err());
        fs::remove_dir(&backup)?;
        publish_runtime(&stage, &runtime, true)?;
        assert_eq!(fs::read(backup.join("custom.lua"))?, b"keep");
        assert_eq!(fs::read(runtime.join("txAdmin.exe"))?, b"new");
        assert_eq!(fs::read(root.join("server.cfg"))?, b"config");
        assert_eq!(fs::read(root.join("txData/profile"))?, b"profile");
        Ok(())
    }

    #[test]
    fn dashboard_setup_checks_existing_runtime_before_repairing_node() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("txRuntime");
        let host = runtime.join("txAdmin.exe");
        let node = root.join("node.exe");
        let requests = std::cell::Cell::new(0);
        let setup = || {
            dashboard_base(
                root,
                &runtime,
                &hex(&Sha256::digest(b"host")),
                |_| panic!("unexpected runtime download"),
                || {
                    install_node(root, None, 4, &hex(&Sha256::digest(b"node")), |path| {
                        requests.set(requests.get() + 1);
                        fs::write(path, b"node")?;
                        Ok(())
                    })
                },
                |path| {
                    assert_eq!(path, runtime);
                    assert_eq!(fs::read(&node)?, b"node");
                    Ok(())
                },
            )
        };
        fs::create_dir(&runtime)?;
        fs::write(&host, b"wrong")?;
        assert!(
            setup()
                .unwrap_err()
                .to_string()
                .contains("Unexpected txAdmin host")
        );
        assert_eq!(requests.get(), 0);
        assert!(!node.exists());
        fs::remove_dir_all(&runtime)?;
        fs::write(&runtime, b"file")?;
        assert!(
            setup()
                .unwrap_err()
                .to_string()
                .contains("Invalid txRuntime")
        );
        assert_eq!(requests.get(), 0);
        assert!(!node.exists());
        fs::remove_file(&runtime)?;
        fs::create_dir(&runtime)?;
        fs::write(&host, b"host")?;
        setup()?;
        setup()?;
        assert_eq!(requests.get(), 1);
        assert_eq!(fs::read(node)?, b"node");
        Ok(())
    }

    #[test]
    fn prepares_the_verified_dashboard_while_dependencies_are_pending() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let runtime = root.join("txRuntime");
        let setup = |ready: bool| {
            let (send, receive) = std::sync::mpsc::channel::<PathBuf>();
            dashboard_base(
                root,
                &runtime,
                &hex(&Sha256::digest(b"host")),
                |stage| install(&stage.join("FXServer.exe"), b"host"),
                || {
                    let stage = receive.recv_timeout(Duration::from_secs(10))?;
                    assert_eq!(stage.parent(), Some(root));
                    assert!(!runtime.exists());
                    assert_eq!(fs::read(stage.join("txAdmin.exe"))?, b"host");
                    assert_eq!(fs::read(stage.join("FXServer.exe"))?, b"game");
                    ensure!(ready, "dependency failed");
                    Ok(())
                },
                |stage| {
                    assert!(!stage.join("FXServer.exe").exists());
                    install_host(b"game".to_vec(), stage, "FXServer.exe")?;
                    send.send(stage.to_owned())?;
                    Ok(())
                },
            )
        };
        assert_eq!(setup(false).unwrap_err().to_string(), "dependency failed");
        assert!(fs::read_dir(root)?.next().is_none());
        setup(true)?;
        assert_eq!(fs::read(runtime.join("txAdmin.exe"))?, b"host");
        assert_eq!(fs::read(runtime.join("FXServer.exe"))?, b"game");
        Ok(())
    }

    #[test]
    fn rejects_invalid_dashboard_hosts_and_incomplete_preparation_before_publication() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let runtime = root.join("txRuntime");
        let host_hash = hex(&Sha256::digest(b"host"));
        let failure = dashboard_base(
            root,
            &runtime,
            &host_hash,
            |stage| install(&stage.join("FXServer.exe"), b"wrong"),
            || Ok(()),
            |_| panic!("unverified host reached dashboard preparation"),
        )
        .unwrap_err();
        assert!(failure.to_string().contains("Unexpected txAdmin host"));
        let failure = dashboard_base(
            root,
            &runtime,
            &host_hash,
            |stage| install(&stage.join("FXServer.exe"), b"host"),
            || anyhow::bail!("dependency failed"),
            |stage| {
                install(&stage.join("partial"), b"partial")?;
                anyhow::bail!("game host failed")
            },
        )
        .unwrap_err();
        assert_eq!(failure.to_string(), "game host failed\ndependency failed");
        assert!(fs::read_dir(root)?.next().is_none());
        Ok(())
    }

    #[test]
    fn dashboard_setup_reports_all_failed_transfers_and_retries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("txRuntime");
        let fail = |name| -> Result<()> {
            let (url, worker) =
                interrupted_server(vec!["403 Forbidden\r\nContent-Length: 0\r\n\r\n"])?;
            let file = tempfile::NamedTempFile::new()?;
            let result = transfer(&url, file.path(), name);
            worker.join().unwrap()?;
            result
        };
        let setup = |archive: bool, dict: bool, node: bool| {
            dashboard_base(
                root,
                &runtime,
                &hex(&Sha256::digest(b"host")),
                |stage| {
                    if archive {
                        return fail("Cfx runtime");
                    }
                    fs::write(stage.join("FXServer.exe"), b"host")?;
                    Ok(())
                },
                || {
                    install_dependencies(
                        false,
                        || {
                            if dict {
                                fail("OneSync dictionary")
                            } else {
                                Ok(())
                            }
                        },
                        || if node { fail("Node.js") } else { Ok(()) },
                    )
                },
                |_| Ok(()),
            )
        };
        for (archive, dict, node) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let error = setup(archive, dict, node).unwrap_err();
            let text = format!("{error:#}");
            for (name, failed) in [
                ("Cfx runtime", archive),
                ("OneSync dictionary", dict),
                ("Node.js", node),
            ] {
                assert_eq!(text.matches(name).count(), usize::from(failed), "{text}");
            }
            assert!(!text.contains("private-test-marker") && !text.contains("http://"));
        }
        setup(false, false, false)?;
        assert_eq!(fs::read(runtime.join("txAdmin.exe"))?, b"host");
        Ok(())
    }

    #[test]
    fn monitor_upgrade_reuses_only_an_identical_backup() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().canonicalize()?;
        let backup = root.join("before.lua");
        let path = root.join("menu.lua");
        let old = b"old\r\n";
        let expected = hex(&Sha256::digest(b"old\n"));
        fs::write(&path, old)?;
        fs::write(&backup, b"other")?;
        assert!(upgrade_monitor_script(&path, &backup, b"new", &expected).is_err());
        assert_eq!(fs::read(&path)?, old);
        assert_eq!(fs::read(&backup)?, b"other");
        fs::write(&backup, old)?;
        upgrade_monitor_script(&path, &backup, b"new", &expected)?;
        assert_eq!(fs::read(&path)?, b"new");
        assert_eq!(fs::read(&backup)?, old);
        Ok(())
    }

    #[test]
    fn monitor_upgrade_preserves_custom_scripts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("server.lua");
        let backup = directory.path().join("backup.lua");
        fs::write(&path, b"custom")?;
        assert!(upgrade_monitor_script(&path, &backup, b"updated", "unrecognized").is_err());
        assert_eq!(fs::read(path)?, b"custom");
        assert!(!backup.exists());
        Ok(())
    }

    fn interrupted_server(
        replies: Vec<&'static str>,
    ) -> Result<(String, std::thread::JoinHandle<Result<()>>)> {
        use std::{io::BufRead, net::TcpListener};
        let server = TcpListener::bind("127.0.0.1:0")?;
        server.set_nonblocking(true)?;
        let url = format!(
            "http://{}/fixture?signature=private-test-marker",
            server.local_addr()?
        );
        let worker = std::thread::spawn(move || -> Result<()> {
            let started = Instant::now();
            for (i, response) in replies.into_iter().enumerate() {
                let mut stream = loop {
                    match server.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && started.elapsed() < Duration::from_secs(12) =>
                        {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => return Err(e.into()),
                    }
                };
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let headers = std::io::BufReader::new(&stream)
                    .lines()
                    .map_while(|line| line.ok().filter(|s| !s.is_empty()))
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase();
                assert_eq!(headers.contains("range: bytes=3-"), i == 1);
                assert_eq!(headers.contains("if-range: \"test\""), i == 1);
                write!(stream, "HTTP/1.1 {response}")?;
            }
            Ok(())
        });
        Ok((url, worker))
    }

    const HALF: &str = "200 OK\r\nETag: \"test\"\r\nContent-Length: 6\r\n\r\nabc";
    const REST: &str = "206 Partial Content\r\nETag: \"test\"\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\ndef";
    const FULL: &str = "200 OK\r\nETag: \"changed\"\r\nContent-Length: 2\r\n\r\n12";

    #[test]
    fn retries_partial_transfers_without_splicing_different_versions() -> Result<()> {
        for (replies, expected) in [
            (vec![HALF, REST], "abcdef"),
            (vec![HALF, FULL], "12"),
            (
                vec![
                    HALF,
                    "206 Partial Content\r\nETag: \"changed\"\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\nxyz",
                    FULL,
                ],
                "12",
            ),
        ] {
            let (url, worker) = interrupted_server(replies)?;
            let file = tempfile::NamedTempFile::new()?;
            transfer(&url, file.path(), "test")?;
            worker.join().unwrap()?;
            assert_eq!(fs::read(file.path())?, expected.as_bytes());
        }
        Ok(())
    }

    #[test]
    fn corrupt_partial_node_is_never_installed() -> Result<()> {
        let bad = "200 OK\r\nETag: \"test\"\r\nContent-Length: 6\r\n\r\nxbz";
        let (url, worker) = interrupted_server(vec![bad, REST])?;
        let root = tempfile::tempdir()?;
        let hash = hex(&Sha256::digest(b"abcdef"));
        let error = install_node(root.path(), None, 6, &hash, |stage| {
            transfer(&url, stage, "Node.js")
        })
        .unwrap_err();
        worker.join().unwrap()?;
        assert!(error.to_string().contains("SHA-256 mismatch"));
        assert_eq!(fs::read_dir(root.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn progress_reports_bytes_and_elapsed_time_without_a_known_total() {
        let mut progress = Progress::new("Cfx runtime", 3);
        progress.advance(2, None);
        let line = progress.line(None);
        assert!(line.contains("Cfx runtime  5 bytes"));
        assert!(line.contains("MiB/s") && line.ends_with('s'));
        assert!(!line.contains('%'));
        assert!(progress.line(Some(10)).contains("50%"));
    }

    #[test]
    fn status_errors_hide_signed_urls() -> Result<()> {
        let (url, worker) = interrupted_server(vec!["403 Forbidden\r\nContent-Length: 0\r\n\r\n"])?;
        let file = tempfile::NamedTempFile::new()?;
        let error = transfer(&url, file.path(), "Node.js").unwrap_err();
        worker.join().unwrap()?;
        let text = format!("{error:#}");
        assert!(text.contains("403") && text.contains("Node.js"));
        assert!(!text.contains("private-test-marker") && !text.contains("http://"));
        Ok(())
    }

    #[test]
    fn resume_requires_exact_offset_and_strong_validator() {
        let mut h = Headers::default();
        for line in ["HTTP/2 206", "ETag: \"v1\"", "Content-Range: bytes 4-9/10"] {
            h.line(line.as_bytes());
        }
        assert_eq!(h.resumed_length(4, "\"v1\""), Some(10));
        assert_eq!(h.resumed_length(3, "\"v1\""), None);
        assert_eq!(h.resumed_length(4, "\"v2\""), None);
        h.line(b"Content-Length: 5");
        assert_eq!(h.resumed_length(4, "\"v1\""), None);
        h.line(b"HTTP/2 206");
        h.line(b"ETag: W/\"v1\"");
        assert!(h.etag.is_none());
        h.line(b"ETag: \"v1\", \"v2\"");
        assert!(h.etag.is_none());
    }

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
    #[ignore = "requires CFX_RUNTIME_ARCHIVE pointing to the pinned Windows server.7z"]
    fn installs_verified_dashboard_from_real_archive() -> Result<()> {
        let archive = env::var_os("CFX_RUNTIME_ARCHIVE").context("Missing CFX_RUNTIME_ARCHIVE")?;
        let root = tempfile::tempdir()?;
        let runtime = root.path().join("txRuntime");
        fs::copy(archive, root.path().join(".fxserver-runtime.7z"))?;
        let started = Instant::now();
        dashboard_base(
            root.path(),
            &runtime,
            HOST_HASH,
            unpack_runtime,
            || Ok(()),
            |stage| prepare_dashboard(stage, b"game".to_vec()),
        )?;
        println!("Dashboard prepared in {} ms", started.elapsed().as_millis());
        assert_eq!(fs::read(runtime.join("FXServer.exe"))?, b"game");
        dashboard_resources(&runtime)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires CFX_PREVIOUS_ARCHIVE and CFX_RUNTIME_ARCHIVE for Windows 38781 and 38790"]
    fn upgrades_verified_runtimes_without_downloading_or_changing_profile() -> Result<()> {
        let previous =
            env::var_os("CFX_PREVIOUS_ARCHIVE").context("Missing CFX_PREVIOUS_ARCHIVE")?;
        let current = env::var_os("CFX_RUNTIME_ARCHIVE").context("Missing CFX_RUNTIME_ARCHIVE")?;
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let runtime = root.join("txRuntime");
        let escrow_runtime = root.join("escrowRuntime");
        let cache = root.join(".fxserver-runtime.7z");
        let previous_hash = "f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624";
        fs::copy(previous, &cache)?;
        let offline = |_: &Path| -> Result<()> { panic!("unexpected download") };
        dashboard_base(
            root,
            &runtime,
            PREVIOUS_HOST_HASH,
            |path| unpack_cached_runtime(path, previous_hash, 256 * 1024 * 1024, offline),
            || Ok(()),
            |_| Ok(()),
        )?;
        fs::create_dir(&escrow_runtime)?;
        let instance = "citizen-server-instance.dll";
        fs::copy(runtime.join(instance), escrow_runtime.join(instance))?;
        fs::create_dir(root.join("txData"))?;
        fs::write(root.join("txData/profile"), b"profile")?;
        fs::write(runtime.join("custom.lua"), b"keep")?;
        fs::copy(current, &cache)?;
        ensure!(
            digest(&cache, "fixture")? == ARCHIVE_HASH,
            "Wrong 38790 archive"
        );
        let upgrade = |tamper: bool| {
            dashboard_base(
                root,
                &runtime,
                HOST_HASH,
                |path| unpack_cached_runtime(path, ARCHIVE_HASH, 256 * 1024 * 1024, offline),
                || Ok(()),
                |stage| {
                    if tamper {
                        assert_ne!(stage, runtime);
                        fs::write(
                            stage.join("citizen/system_resources/monitor/nui/index.html"),
                            b"modified",
                        )?;
                    }
                    prepare_dashboard(stage, b"game".to_vec())
                },
            )
        };
        let error = upgrade(true).unwrap_err();
        assert!(error.to_string().contains("failed SHA-256 validation"));
        assert_eq!(
            digest(&runtime.join("txAdmin.exe"), "old")?,
            PREVIOUS_HOST_HASH
        );
        assert_eq!(fs::read(runtime.join("custom.lua"))?, b"keep");
        assert_eq!(fs::read(root.join("txData/profile"))?, b"profile");
        assert!(!root.join("txRuntime.38781").try_exists()?);
        upgrade(false)?;
        assert_eq!(fs::read(runtime.join("FXServer.exe"))?, b"game");
        escrow(root, b"worker".to_vec())?;
        fs::remove_file(cache)?;
        upgrade(false)?;
        escrow(root, b"worker".to_vec())?;
        assert_eq!(fs::read(root.join("txData/profile"))?, b"profile");
        assert_eq!(fs::read(root.join("txRuntime.38781/custom.lua"))?, b"keep");
        assert_eq!(
            digest(&root.join("escrowRuntime.38781").join(instance), "old")?,
            PREVIOUS_INSTANCE_HASH
        );
        assert_eq!(
            fs::read(runtime.join(instance))?,
            fs::read(escrow_runtime.join(instance))?
        );
        Ok(())
    }

    fn runtime_fixture() -> Result<Vec<u8>> {
        let bytes = STANDARD.decode(concat!(
            "N3q8ryccAARESVETsAAAAAAAAAAhAAAAAAAAALlom/TgIAYAN10AORlKzbZp7lJAwvfOXZ517bcobCBV",
            "Zgsq4v/BziCQccZfj5ImD2dC5ZBJfid8ntfiUvl1kN5TAAAAAIEzB64P0ePZhKCKabC54T1dE4nG+Low",
            "C1NdBHE9eUnVKLV8foNt7e9vGHkwpyezBSFUEh4tNlo2p0locnyLu292OPHH/V3F/g9KSKqX25XjA0WI",
            "1kESS4gJmleYIZljwzx5JUMTZf6yqWF7qvYHABcGPwEJcQAHCwEAASMDAQEFXQAQAAAMgJIKAWler1wAAA=="
        ))?;
        Ok(bytes)
    }

    #[test]
    fn runtime_cache_replaces_stale_data_only_after_verification() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let cache = root.join(".fxserver-runtime.7z");
        let stage = root.join("stage");
        let bytes = runtime_fixture()?;
        let hash = hex(&Sha256::digest(&bytes));
        let limit = bytes.len() as u64;
        fs::write(&cache, b"old")?;
        let error = unpack_cached_runtime(&stage, &hash, limit, |path| {
            fs::write(path, b"partial")?;
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into())
        })
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::StorageFull
        );
        assert_eq!(fs::read_dir(root)?.count(), 1);
        let error = unpack_cached_runtime(&stage, &hash, limit, |path| {
            fs::write(path, b"bad")?;
            Ok(())
        })
        .unwrap_err();
        assert!(error.to_string().contains("SHA-256 mismatch"));
        assert!(!stage.exists());
        assert_eq!(fs::read(&cache)?, b"old");
        unpack_cached_runtime(&stage, &hash, limit, |path| {
            fs::write(path, &bytes)?;
            Ok(())
        })?;
        assert_eq!(fs::read(&cache)?, bytes);
        Ok(())
    }

    #[test]
    fn runtime_cache_is_optional_when_over_budget_or_unwritable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let bytes = runtime_fixture()?;
        let hash = hex(&Sha256::digest(&bytes));
        let cache = root.join(".fxserver-runtime.7z");
        let limit = bytes.len() as u64;
        for budget in [limit - 1, limit] {
            let stage = tempfile::tempdir_in(root)?;
            unpack_cached_runtime(stage.path(), &hash, budget, |path| {
                fs::write(path, &bytes)?;
                Ok(())
            })?;
            assert_eq!(fs::read(stage.path().join("monitor.txt"))?, b"monitor");
            if budget < limit {
                assert!(!cache.exists());
                fs::create_dir(&cache)?;
            }
        }
        assert!(cache.is_dir());
        Ok(())
    }

    #[test]
    fn runtime_cache_repairs_missing_dashboard_without_touching_configuration() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let config = root.join("server.cfg");
        fs::write(&config, b"custom")?;
        let bytes = runtime_fixture()?;
        let hash = hex(&Sha256::digest(&bytes));
        fs::write(root.join(".fxserver-runtime.7z"), &bytes)?;
        let runtime = root.join("txRuntime");
        dashboard_base(
            root,
            &runtime,
            &hex(&Sha256::digest(b"monitor")),
            |stage| {
                unpack_cached_runtime(stage, &hash, bytes.len() as u64, |_| {
                    panic!("unexpected download")
                })?;
                fs::rename(stage.join("monitor.txt"), stage.join("FXServer.exe"))?;
                Ok(())
            },
            || Ok(()),
            |_| Ok(()),
        )?;
        assert_eq!(fs::read(runtime.join("txAdmin.exe"))?, b"monitor");
        assert_eq!(fs::read(config)?, b"custom");
        Ok(())
    }

    #[test]
    fn runtime_cache_retries_failed_extraction() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let bytes = runtime_fixture()?;
        let hash = hex(&Sha256::digest(&bytes));
        let blocked = root.join("blocked");
        fs::create_dir(&blocked)?;
        fs::write(blocked.join("citizen"), b"occupied")?;
        let mut downloads = 0;
        let mut unpack = |target: &Path| {
            unpack_cached_runtime(target, &hash, bytes.len() as u64, |path| {
                downloads += 1;
                fs::write(path, &bytes)?;
                Ok(())
            })
        };
        let error = unpack(&blocked).unwrap_err();
        assert!(error.to_string().contains("Cannot extract"));
        let stage = root.join("repair");
        unpack(&stage)?;
        assert_eq!(downloads, 1);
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
    fn node_copy_and_download_survive_offline_restarts_and_reject_tampering() -> Result<()> {
        let hash = hex(&Sha256::digest(b"abcdef"));
        for local in [true, false] {
            let dir = tempfile::tempdir()?;
            let source = dir.path().join("source");
            let node = dir.path().join("node.exe");
            fs::write(&source, if local { b"abcdef" } else { b"broken" })?;
            let mut fetched = false;
            install_node(dir.path(), Some(&source), 6, &hash, |stage| {
                fetched = true;
                let (url, worker) = interrupted_server(vec![HALF, REST])?;
                transfer(&url, stage, "Node.js")?;
                worker.join().unwrap()?;
                Ok(())
            })?;
            assert_eq!(fetched, !local);
            assert_eq!(fs::read(&node)?, b"abcdef");
            let offline = |_: &Path| -> Result<()> { panic!("unexpected download") };
            install_node(dir.path(), None, 6, &hash, offline)?;
            fs::write(&node, b"broken")?;
            assert!(install_node(dir.path(), None, 6, &hash, offline).is_err());
            assert_eq!(fs::read(node)?, b"broken");
        }
        Ok(())
    }

    #[test]
    fn installed_node_must_match_the_pinned_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("node.exe");
        fs::write(&source, b"other version")?;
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
