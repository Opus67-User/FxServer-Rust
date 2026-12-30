mod pause;
pub(crate) mod requests;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsString,
    fmt, io,
    io::{BufRead, BufReader, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::config::ServerConfig;
pub(crate) use pause::{RATE_LIMITED, delay};

fn peer_ipv4(peer: SocketAddr) -> Result<u32> {
    match peer.ip().to_canonical() {
        std::net::IpAddr::V4(ip) => Ok(u32::from(ip)),
        ip if ip.is_loopback() => Ok(u32::from(std::net::Ipv4Addr::LOCALHOST)),
        _ => bail!("The Cfx bridge requires an IPv4 peer"),
    }
}

const MAX_REQUEST: usize = 8 * 1024 * 1024;
const MAX_RESPONSE: usize = 16 * 1024 * 1024;
pub(crate) const MAX_FILE: usize = 64 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
const MAX_STARTUP_REPLY: usize = 8192;
const FATAL: &str = "Fatal Error: ";
const FAILURE_WAIT: Duration = Duration::from_secs(1);
const PROFILE_PREFIX: &str = "fx-profile-";
const PROFILE_LIFETIME: Duration = Duration::from_secs(600);
const RESOURCE_PREFIX: &str = "fx-resource-";
pub(crate) const CSHARP_PREFIX: &str = "fx-csharp-";
const RESOURCE_LIFETIME: Duration = Duration::from_secs(60);

#[cfg(windows)]
pub(crate) fn configure(args: &[OsString]) -> Result<ServerConfig> {
    ensure!(
        cfg!(cfx_escrow_bridge),
        "--cfx-escrow requires a Windows x64 build with the optional Cfx bridge. See docs/svadhesive.md"
    );
    ensure!(
        !cfg!(target_feature = "crt-static"),
        "CoreRT requires the shared MSVC runtime. Start the Windows package with FXServer.exe --escrow"
    );
    let exe = std::env::current_exe()?;
    let package = exe
        .parent()
        .filter(|dir| dir.ends_with("escrowRuntime"))
        .and_then(Path::parent)
        .filter(|root| cfg!(fxserver_escrow_host) || root.join("portable-setup.exe").is_file());
    configure_game(args, package, false)
}

#[cfg(not(windows))]
pub(crate) fn configure(args: &[OsString]) -> Result<ServerConfig> {
    let package = std::env::current_exe()?;
    let package = package.parent().context("missing server directory")?;
    ensure!(
        cfg!(all(target_os = "linux", target_arch = "x86_64"))
            && package.join(LICENSE_HOST).is_file(),
        "--cfx-escrow needs {LICENSE_HOST} from the Linux package beside the server. See docs/linux.md"
    );
    original_host(package, LICENSE_HOST)?;
    let package = package.join("start.sh").is_file().then_some(package);
    configure_game(args, package, false)
}

#[cfg(not(windows))]
pub(crate) const LICENSE_HOST: &str = "license-host";

#[cfg(not(windows))]
pub(crate) fn original_host(directory: &Path, host: &str) -> Result<Command> {
    let runtime = directory.join("cfx");
    let loader = runtime.join("ld-musl-x86_64.so.1");
    ensure!(
        loader.is_file(),
        "the original Cfx runtime is missing. Run ./start.sh --cfx once, it downloads the runtime"
    );
    let libraries = [
        runtime.clone(),
        runtime.join("lib"),
        runtime.join("usr-lib"),
    ];
    let mut command = isolated(&loader);
    command
        .arg("--library-path")
        .arg(std::env::join_paths(libraries)?)
        .arg("--")
        .arg(directory.join(host));
    Ok(command)
}

pub(crate) fn configure_game(
    args: &[OsString],
    package: Option<&Path>,
    managed: bool,
) -> Result<ServerConfig> {
    let mut key = Zeroizing::new(String::new());
    let mut config = ServerConfig::load_startup(args, package, Some(&mut key))?;
    if key.is_empty() {
        key = std::env::var("CFX_BENCH_LICENSE_KEY")
            .unwrap_or_default()
            .into();
    }
    #[cfg(windows)]
    unsafe {
        std::env::remove_var("CFX_BENCH_LICENSE_KEY");
    }
    if managed && key.is_empty() {
        ensure!(
            config.escrow_lua_resources.is_empty(),
            "Trusted Escrow Lua requires sv_licenseKey in the active txAdmin profile CFG"
        );
        if config.online {
            crate::console::error!(
                "txAdmin: no sv_licenseKey in the active CFG. Online players need signed admission. Configure a key and restart the game server."
            );
        } else {
            crate::console::error!(
                "txAdmin: no sv_licenseKey in the active CFG. Starting local development mode without Asset Escrow."
            );
        }
        return Ok(config);
    }
    ensure!(
        config.local_game
            && (config.online
                || (config.bind.ip().is_loopback()
                    && config
                        .tcp_endpoints
                        .iter()
                        .chain(&config.udp_endpoints)
                        .all(|a| a.ip().is_loopback()))),
        "Asset Escrow requires a local_game profile with a valid network mode"
    );
    ensure!(
        !key.is_empty() && key.len() <= 256 && key.bytes().all(|c| c.is_ascii_graphic()),
        "expected a private sv_licenseKey in an executed CFG or CFX_BENCH_LICENSE_KEY"
    );
    let convars = config.startup_convars();
    let settings = json!({
        "game": convars["gamename"],
        "build": convars["sv_enforcegamebuild"],
        "capacity": config.max_clients(),
        "population": config.local_onesync_population,
        "pure": convars["sv_purelevel"],
        "scriptHook": convars["sv_scripthookallowed"],
        "hostSupport": convars["sv_enhancedhostsupport"],
        "minTrust": convars["sv_authmintrust"],
        "maxVariance": convars["sv_authmaxvariance"],
        "steam": convars["sv_enforcesteamauth"],
        "onesync": match config.onesync_settings() {
            None => "off",
            Some(settings) if settings.big => "on",
            Some(_) => "legacy",
        },
    });
    let trusted = std::mem::take(&mut config.escrow_lua_resources);
    let service = pause::launch(&config.server_root, std::thread::sleep, || {
        Service::launch(key.clone(), settings.clone(), trusted.clone())
    })?;
    config.escrow = Some(service);
    Ok(config)
}

pub(crate) fn write_packet(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}

pub(crate) fn read_packet(reader: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    reader.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > limit {
        return Err(io::Error::other("Cfx message too large"));
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn failure_reason(packet: &[u8]) -> Option<String> {
    serde_json::from_slice::<BTreeMap<String, String>>(packet)
        .ok()?
        .remove("error")
}

fn authenticate(
    input: &mut impl Write,
    output: &mut impl Read,
    key: Zeroizing<String>,
    settings: Value,
    profile: bool,
) -> Result<BTreeMap<String, String>> {
    let ready = read_packet(output, MAX_STARTUP_REPLY).context(
        "Cfx resource host stopped before authentication. No key was sent. Check the Escrow host and component installation"
    )?;
    if let Some(reason) = failure_reason(&ready) {
        bail!(
            "Cfx resource host stopped before authentication. No key was sent. Your sv_licenseKey was not the cause: {reason}"
        );
    }
    ensure!(
        matches!(ready.as_slice(), b"38781" | b"38790"),
        "Cfx artifact or bridge rejected"
    );
    let timing = if profile {
        let bytes = read_packet(output, 8)?;
        let micros = u64::from_le_bytes(
            bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("invalid Cfx timing"))?,
        );
        Some((micros, std::time::Instant::now()))
    } else {
        None
    };
    write_packet(input, key.as_bytes())?;
    write_packet(input, &serde_json::to_vec(&settings)?)?;
    let data =
        read_packet(output, MAX_STARTUP_REPLY).context("Cfx license authentication failed")?;
    if let Some(reason) = failure_reason(&data) {
        ensure!(
            !reason.contains(key.as_str()),
            "Cfx license authentication failed"
        );
        bail!("Cfx license authentication failed: {reason}");
    }
    if let Some((hash_us, started)) = timing {
        crate::console::info!(
            "Cfx startup hash_ms={:.3} auth_ms={:.3}",
            hash_us as f64 / 1000.0,
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    let vars: BTreeMap<String, String> = serde_json::from_slice(&data)?;
    ensure!(
        vars.get("sv_licenseKeyToken")
            .is_some_and(|s| !s.is_empty())
            && vars.iter().all(|(name, value)| {
                matches!(
                    name.as_str(),
                    "sv_licenseKeyToken" | "sv_serverId" | "nucleusToken" | "listingToken"
                ) && !value.contains(key.as_str())
            }),
        "unexpected Cfx server metadata"
    );
    crate::console::line(
        crate::console::SERVER,
        format_args!(
            "{} {} Cfx license authentication succeeded. Rust owns the game transport.",
            if cfg!(windows) { "Windows" } else { "Linux" },
            String::from_utf8_lossy(&ready)
        ),
        !crate::console::styled(),
    );
    Ok(vars)
}

fn fatal_error(errors: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, reason) = mpsc::channel();
    std::thread::spawn(move || {
        let mut errors = BufReader::new(errors);
        let mut line = Vec::new();
        let mut next = |line: &mut Vec<u8>| {
            let mut part = errors.by_ref().take(MAX_STARTUP_REPLY as u64);
            part.read_until(b'\n', line)
        };
        while matches!(next(&mut line), Ok(length) if length > 0) {
            let text = String::from_utf8_lossy(&line);
            if let Some((_, text)) = text.split_once(FATAL) {
                let _ = sender.send(text.trim().chars().take(1024).collect());
            }
            line.clear();
        }
    });
    reason
}

pub(crate) fn remove_folder(path: &Path) -> io::Result<()> {
    let mut attempts = 0;
    loop {
        match std::fs::remove_dir_all(path) {
            Err(error) if path.exists() => {
                attempts += 1;
                if attempts == 40 {
                    return Err(error);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return Ok(()),
        }
    }
}

type Reply = (Value, Vec<u8>);

fn exchange(worker: &mut (impl Read + Write), body: &[u8]) -> Result<Reply> {
    write_packet(worker, body)?;
    let header = read_packet(worker, MAX_RESPONSE)?;
    let bytes = read_packet(worker, MAX_FILE)?;
    Ok((serde_json::from_slice(&header)?, bytes))
}

struct Request {
    body: Vec<u8>,
    reply: mpsc::SyncSender<Result<Reply>>,
}

struct Process {
    child: Mutex<Child>,
    requests: mpsc::SyncSender<Request>,
    root: tempfile::TempDir,
}

impl Process {
    fn terminate(&self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }

    fn receive<T>(&self, receiver: mpsc::Receiver<Result<T>>) -> Result<T> {
        match receiver.recv_timeout(TIMEOUT) {
            Ok(result) => result,
            Err(error) => {
                self.terminate();
                bail!("Cfx resource host did not respond ({error})")
            }
        }
    }

    fn request(&self, body: Value) -> Result<Reply> {
        let body = serde_json::to_vec(&body)?;
        ensure!(body.len() <= MAX_REQUEST, "Cfx request too large");
        let (reply, result) = mpsc::sync_channel(1);
        self.requests
            .try_send(Request { body, reply })
            .map_err(|_| anyhow::anyhow!("Cfx resource host is unavailable or busy"))?;
        self.receive(result)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.terminate();
        let _ = remove_folder(self.root.path());
    }
}

pub(crate) fn isolated(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command.env_clear();
    for name in [
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMFILES",
        "PROGRAMDATA",
        "TMP",
        "TEMP",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

pub(crate) struct OriginalServer {
    child: Child,
    root: tempfile::TempDir,
    address: SocketAddr,
    failure: mpsc::Receiver<String>,
}

impl OriginalServer {
    pub(crate) fn running(&mut self) -> bool {
        let config = self.root.path().join("server.cfg");
        if config.exists()
            && std::net::TcpStream::connect_timeout(&self.address, Duration::from_millis(100))
                .is_ok()
        {
            let _ = std::fs::remove_file(config);
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) fn rate_limited(&self) -> bool {
        self.failure
            .recv_timeout(FAILURE_WAIT)
            .is_ok_and(|reason| reason.contains(RATE_LIMITED))
    }
}

impl Drop for OriginalServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = remove_folder(self.root.path());
    }
}

pub(crate) fn remove_abandoned_folders(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let lifetime = if name.starts_with(PROFILE_PREFIX) {
            PROFILE_LIFETIME
        } else if name.starts_with(RESOURCE_PREFIX) || name.starts_with(CSHARP_PREFIX) {
            RESOURCE_LIFETIME
        } else {
            continue;
        };
        let old = entry.metadata().is_ok_and(|data| {
            data.is_dir()
                && data
                    .modified()
                    .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > lifetime))
        });
        let path = temp.join(format!("{name}-old"));
        if !old || std::fs::rename(entry.path(), &path).is_err() {
            continue;
        }
        if let Err(error) = remove_folder(&path)
            && name.starts_with(PROFILE_PREFIX)
        {
            crate::console::error!(
                "Could not delete {}, which can hold your license key: {error}. Delete the folder yourself.",
                path.display()
            );
        }
    }
}

fn original_runtime(executable: &Path) -> Option<std::path::PathBuf> {
    let runtime = executable.parent()?;
    [runtime.to_owned(), runtime.with_file_name("txRuntime")]
        .into_iter()
        .find(|path| path.join("txAdmin.exe").is_file() && path.join("citizen").is_dir())
}

fn profile_config(key: &str, address: SocketAddr, slots: &str) -> Zeroizing<String> {
    Zeroizing::new(format!(
        "set sv_licenseKey \"{key}\"\nendpoint_add_tcp \"{address}\"\nendpoint_add_udp \"{address}\"\nsv_lan false\nsv_master1 \"\"\nsv_maxclients {slots}\n"
    ))
}

#[derive(Clone)]
pub(crate) struct Service {
    trusted: Arc<HashSet<String>>,
    process: Arc<Process>,
    active: Arc<Mutex<BTreeMap<String, String>>>,
    pub(crate) public_info: BTreeMap<String, String>,
    pub(crate) nucleus_token: String,
    pub(crate) listing_token: String,
    key: Arc<Zeroizing<String>>,
    scripts: Arc<Mutex<Option<Streams>>>,
}

pub(crate) type Streams = (ChildStdin, ChildStdout);
pub(crate) type Imports = BTreeMap<String, (String, PathBuf)>;

impl fmt::Debug for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CfxResourceHost")
    }
}

impl Service {
    pub(crate) fn start_original(&self, slots: &str) -> Result<Option<OriginalServer>> {
        let Some(runtime) = original_runtime(&std::env::current_exe()?) else {
            return Ok(None);
        };
        let address = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let root = tempfile::Builder::new().prefix(PROFILE_PREFIX).tempdir()?;
        std::fs::create_dir(root.path().join("resources"))?;
        let config = profile_config(&self.key, address, slots);
        std::fs::write(root.path().join("server.cfg"), config.as_bytes())?;
        let citizen = runtime.join("citizen").to_string_lossy().replace('\\', "/");
        let mut child = isolated(&runtime.join("txAdmin.exe"))
            .args([
                "+set",
                "citizen_dir",
                &format!("{citizen}/"),
                "+exec",
                "server.cfg",
            ])
            .current_dir(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let failure = fatal_error(child.stderr.take().context("missing FXServer errors")?);
        Ok(Some(OriginalServer {
            child,
            root,
            address,
            failure,
        }))
    }

    pub(crate) fn close(&self) {
        self.process.terminate();
        let _ = remove_folder(self.process.root.path());
    }

    pub(crate) async fn wait_for_exit(&self) {
        loop {
            let running = self
                .process
                .child
                .lock()
                .is_ok_and(|mut child| matches!(child.try_wait(), Ok(None)));
            if !running {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub(crate) fn take_scripts(&self) -> Option<Streams> {
        self.scripts.lock().ok()?.take()
    }

    pub(crate) fn runs_lua(&self, name: &str) -> bool {
        self.trusted.contains(name)
    }

    fn launch(key: Zeroizing<String>, settings: Value, trusted: HashSet<String>) -> Result<Self> {
        let root = tempfile::Builder::new().prefix(RESOURCE_PREFIX).tempdir()?;
        let mut command = isolated(&std::env::current_exe()?);
        let profile = crate::startup_profile::enabled();
        if profile {
            command.env("FXSERVER_STARTUP_PROFILE", "1");
        }
        let license = key.clone();
        let listener = requests::Listener::new()?;
        command.arg("--cfx-escrow-worker");
        listener.pass_to(&mut command);
        let mut child = command
            .current_dir(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("starting the isolated Rust resource host")?;
        let failure = fatal_error(child.stderr.take().context("missing resource errors")?);
        let mut input = child.stdin.take().context("missing resource input")?;
        let mut output = child.stdout.take().context("missing resource output")?;
        let worker = child.id();
        let (requests, queue) = mpsc::sync_channel::<Request>(32);
        let process = Arc::new(Process {
            child: Mutex::new(child),
            requests,
            root,
        });
        let (ready, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("cfx-resources".into())
            .spawn(move || {
                let init = authenticate(&mut input, &mut output, key, settings, profile)
                    .and_then(|info| Ok((info, listener.accept(worker)?)));
                let (info, mut requests) = match init {
                    Ok(started) => started,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok((info, (input, output)))).is_err() {
                    return;
                }
                for request in queue {
                    let answer = exchange(&mut requests, &request.body);
                    let failed = answer.is_err();
                    let _ = request.reply.send(answer);
                    if failed {
                        break;
                    }
                }
            })?;
        let (mut info, scripts) = process.receive(result).map_err(|error| {
            process.terminate();
            match failure.recv_timeout(FAILURE_WAIT) {
                Ok(reason) if !reason.contains(license.as_str()) => error.context(reason),
                _ => error,
            }
        })?;
        Ok(Self {
            nucleus_token: info.remove("nucleusToken").unwrap_or_default(),
            listing_token: info.remove("listingToken").unwrap_or_default(),
            key: Arc::new(license),
            trusted: Arc::new(trusted),
            process,
            active: Arc::default(),
            public_info: info,
            scripts: Arc::new(Mutex::new(Some(scripts))),
        })
    }

    pub(crate) fn stage(
        &self,
        source: &str,
        name: &str,
        path: &Path,
        protected: bool,
        imports: &Imports,
    ) -> Result<Asset> {
        ensure!(
            !self.contains(name),
            "duplicate protected client resource name"
        );
        let (mut result, _) = self.process.request(json!({
            "op": "stage",
            "protected": protected,
            "lua": self.runs_lua(source),
            "name": name,
            "source": path.to_str().context("invalid resource path")?,
            "imports": imports,
        }))?;
        if let Some(reason) = result["error"].as_str() {
            bail!("cannot safely stage the Cfx resource: {reason}");
        }
        let metadata: BTreeMap<String, Vec<String>> =
            serde_json::from_value(result["metadata"].take())?;
        let entries = metadata
            .into_iter()
            .flat_map(|(key, values)| values.into_iter().map(move |value| (key.clone(), value)));
        if source != name {
            crate::console::error!("Cfx maps resource {source:?} to client mount {name:?}");
        }
        Ok(Asset {
            name: name.to_owned(),
            source: source.to_owned(),
            folder: serde_json::from_value(result["folder"].take())?,
            metadata: entries.collect(),
            service: self.clone(),
        })
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.active.lock().unwrap().contains_key(name)
    }

    async fn call(&self, input: Value) -> Result<Reply> {
        let worker = self.process.clone();
        tokio::task::spawn_blocking(move || worker.request(input)).await?
    }

    pub(crate) async fn admit(&self, peer: SocketAddr, fields: Value) -> Result<Client> {
        let (mut result, _) = self
            .call(json!({
                "op": "client", "ip": peer_ipv4(peer)?, "port": peer.port(), "fields": fields
            }))
            .await?;
        if let Some(message) = result.get("error").and_then(Value::as_str) {
            let reason = match message {
                "No authentication ticket was specified."
                | "public key request failed."
                | "The server is starting up."
                | "CitizenFX ticket authorization failed. (3)"
                | "CitizenFX ticket authorization failed. (4)" => message,
                _ if message.starts_with("Ticket authorization failed.") => {
                    "Ticket authorization failed."
                }
                _ if message.contains("different game build") => {
                    "The server requires a different game build."
                }
                _ => "Cfx rejected the client.",
            };
            bail!("{reason}");
        }
        let response = result
            .get_mut("reply")
            .context("Cfx admission did not complete")?
            .take();
        let token = response["token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .context("missing Cfx session token")?
            .to_owned();
        ensure!(
            response["protocol"] == 5 && response["netlibVersion"] == 2,
            "unsupported Cfx protocol"
        );
        let identifiers = serde_json::from_value(result["identifiers"].take())?;
        Ok(Client {
            process: self.process.clone(),
            token,
            response,
            identifiers,
            tokens: serde_json::from_value(result["tokens"].take())?,
        })
    }

    pub(crate) async fn configuration(
        &self,
        peer: SocketAddr,
        token: &str,
        filter: Option<&str>,
        mut base: Value,
    ) -> Result<Value> {
        let requested: BTreeSet<_> = filter
            .unwrap_or_default()
            .split(';')
            .take_while(|n| !n.is_empty())
            .collect();
        let names: Vec<_> = self
            .active
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, source)| {
                requested.is_empty()
                    || requested.contains(name.as_str())
                    || requested.contains(source.as_str())
            })
            .map(|(name, _)| name.clone())
            .collect();
        if names.is_empty() {
            return Ok(base);
        }
        let (mut value, _) = self
            .call(json!({
                "op": "client", "ip": peer_ipv4(peer)?, "port": peer.port(), "token": token,
                "fields": { "method": "getConfiguration", "resources": names.join(";") }
            }))
            .await?;
        ensure!(
            value.get("error").is_none(),
            "Cfx refused the client configuration"
        );
        let assets = value
            .get_mut("resources")
            .and_then(Value::as_array_mut)
            .context("missing Cfx configuration")?;
        ensure!(
            assets.len() == names.len()
                && names.iter().all(|name| {
                    assets
                        .iter()
                        .any(|entry| entry["name"].as_str() == Some(name))
                }),
            "incomplete Cfx resource selection"
        );
        base["resources"]
            .as_array_mut()
            .context("invalid Rust configuration")?
            .append(assets);
        value["resources"] = base["resources"].take();
        value["fileServer"] = base["fileServer"].take();
        Ok(value)
    }

    pub(crate) async fn download(
        &self,
        peer: SocketAddr,
        token: &str,
        name: &str,
        file: &str,
    ) -> Result<Vec<u8>> {
        ensure!(self.contains(name), "resource is not active");
        let (ok, bytes) = self
            .call(json!({
                "op": "download", "ip": peer_ipv4(peer)?, "port": peer.port(), "token": token, "name": name, "file": file
            }))
            .await?;
        ensure!(ok == true, "Cfx refused the file request");
        Ok(bytes)
    }
}

pub(crate) struct Client {
    process: Arc<Process>,
    pub(crate) token: String,
    pub(crate) response: Value,
    pub(crate) identifiers: Vec<String>,
    pub(crate) tokens: Vec<String>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let (reply, _) = mpsc::sync_channel(1);
        let body = json!({"op":"release","token":self.token})
            .to_string()
            .into_bytes();
        let _ = self.process.requests.try_send(Request { body, reply });
    }
}

pub(crate) struct Asset {
    pub(crate) name: String,
    source: String,
    pub(crate) folder: PathBuf,
    pub(crate) metadata: Vec<(String, String)>,
    service: Service,
}

impl Asset {
    pub(crate) fn publish(&self) {
        self.service
            .active
            .lock()
            .unwrap()
            .insert(self.name.clone(), self.source.clone());
    }
}

impl Drop for Asset {
    fn drop(&mut self) {
        self.service.active.lock().unwrap().remove(&self.name);
        let result = self
            .service
            .process
            .request(json!({"op":"unstage","name":self.name}));
        if !matches!(result, Ok((Value::Bool(true), _))) {
            crate::console::error!("Cfx could not remove protected resource {:?}", self.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_folders_of_this_server_are_deleted() {
        let temp = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let path = temp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("server.cfg"), "key").unwrap();
            path
        };
        let own = ["fx-profile-one", "fx-resource-one", "fx-csharp-one"].map(folder);
        let other = folder("other");
        remove_abandoned_folders(temp.path());
        assert!(own.iter().chain([&other]).all(|path| path.exists()));

        let old = std::time::SystemTime::now() - PROFILE_LIFETIME * 2;
        for path in own.iter().chain([&other]) {
            let mut options = std::fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.write(true).custom_flags(0x0200_0000);
            }
            #[cfg(not(windows))]
            options.read(true);
            options.open(path).unwrap().set_modified(old).unwrap();
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let library = own[1].join("server.cfg");
            let _held = std::fs::File::options()
                .read(true)
                .share_mode(1)
                .open(&library)
                .unwrap();
            remove_abandoned_folders(temp.path());
            assert!(library.exists());
        }
        remove_abandoned_folders(temp.path());
        assert!(!own.iter().any(|path| path.exists()) && other.exists());
    }

    #[test]
    #[cfg(windows)]
    fn a_folder_in_use_is_deleted_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fx-resource-test");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("resource-bridge.dll"), "x").unwrap();
        let held = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(path.join("resource-bridge.dll"))
            .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        remove_folder(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn the_reason_of_a_failed_license_check_is_read_from_the_error_output() {
        let limited =
            "An error occurred while checking server license key: HTTP 429: 429 Too Many Requests";
        let output = [
            b"noise \xff\n".as_slice(),
            FATAL.as_bytes(),
            limited.as_bytes(),
        ]
        .concat();
        let reason = fatal_error(io::Cursor::new(output));
        assert_eq!(reason.recv_timeout(TIMEOUT).unwrap(), limited);
        assert!(limited.contains(RATE_LIMITED));
        assert!(fatal_error(io::empty()).recv_timeout(TIMEOUT).is_err());
    }

    #[test]
    fn portal_profile_start_reports_the_real_slots_and_stays_unlisted() {
        let config = profile_config("test-key", "127.0.0.1:30125".parse().unwrap(), "128");
        assert!(config.contains("\nsv_maxclients 128\n"));
        assert!(config.contains("\nsv_master1 \"\"\n"));
    }

    #[test]
    fn invalid_timing_frame_fails_before_sending_a_key() -> Result<()> {
        let mut challenge = Vec::new();
        write_packet(&mut challenge, b"38781")?;
        write_packet(&mut challenge, b"bad")?;
        let mut sent = Vec::new();
        let key = Zeroizing::new("not-a-real-key".to_owned());
        assert!(authenticate(&mut sent, &mut &challenge[..], key, json!({}), true).is_err());
        assert!(sent.is_empty());
        Ok(())
    }

    #[test]
    fn framing_rejects_truncation_and_oversized_messages() -> Result<()> {
        let mut data = Vec::new();
        write_packet(&mut data, b"one\0two")?;
        write_packet(&mut data, b"")?;
        let mut bytes = &data[..];
        assert_eq!(read_packet(&mut bytes, 7)?, b"one\0two");
        assert!(read_packet(&mut bytes, 0)?.is_empty());
        assert!(read_packet(&mut &data[..10], 7).is_err());
        assert!(read_packet(&mut &data[..], 6).is_err());
        assert!(read_packet(&mut &[255; 4][..], MAX_FILE).is_err());
        Ok(())
    }

    #[test]
    fn credentials_are_withheld_until_the_verified_bridge_is_ready() -> Result<()> {
        let mut challenge = Vec::new();
        write_packet(&mut challenge, b"wrong artifact")?;
        let mut sent = Vec::new();
        let key = Zeroizing::new("not-a-real-key".to_owned());
        let result = authenticate(&mut sent, &mut &challenge[..], key, json!({}), false);
        assert!(result.is_err());
        assert!(sent.is_empty());
        Ok(())
    }

    #[test]
    fn host_failures_report_their_reason_without_the_key() -> Result<()> {
        let mut startup = Vec::new();
        write_packet(
            &mut startup,
            br#"{"error":"citizen files differ from the original build 38790 artifact"}"#,
        )?;
        let mut sent = Vec::new();
        let key = Zeroizing::new("not-a-real-key".to_owned());
        let error = authenticate(&mut sent, &mut &startup[..], key, json!({}), false).unwrap_err();
        assert!(error.to_string().contains("citizen files differ"));
        assert!(sent.is_empty());

        for (reason, visible) in [("rejected by Cfx", true), ("bad not-a-real-key", false)] {
            let mut replies = Vec::new();
            write_packet(&mut replies, b"38790")?;
            write_packet(
                &mut replies,
                &serde_json::to_vec(&json!({"error": reason}))?,
            )?;
            let key = Zeroizing::new("not-a-real-key".to_owned());
            let error = authenticate(&mut io::sink(), &mut &replies[..], key, json!({}), false)
                .unwrap_err()
                .to_string();
            assert!(error.starts_with("Cfx license authentication failed"));
            assert_eq!(error.contains(reason), visible);
        }
        Ok(())
    }

    #[test]
    fn secret_or_missing_native_announcement_is_rejected() -> Result<()> {
        for response in [
            json!({}),
            json!({"sv_licenseKeyToken":""}),
            json!({"sv_licenseKeyToken":"not-a-real-key"}),
            json!({"sv_licenseKeyToken":"metadata", "sv_licenseKey":"not-a-real-key"}),
        ] {
            let mut challenge = Vec::new();
            write_packet(&mut challenge, b"38781")?;
            write_packet(&mut challenge, &serde_json::to_vec(&response)?)?;
            let key = Zeroizing::new("not-a-real-key".to_owned());
            let error = authenticate(&mut io::sink(), &mut &challenge[..], key, json!({}), false)
                .expect_err("unsafe public metadata");
            assert!(!error.to_string().contains("not-a-real-key"));
        }
        Ok(())
    }
}
