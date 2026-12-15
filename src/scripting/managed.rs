use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::natives::convars::{parse_float, parse_integer};
use super::{MAX_SOURCE_BYTES, ScriptResources, StartupScripts, resolve_file};
use crate::config::{ManagedConfig, SharedStartupState, StartupState, private_convar};

pub(super) fn digest(image: &[u8]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(image) {
        write!(hash, "{byte:02x}").unwrap();
    }
    hash
}

pub(super) fn assembly(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".net.dll")
}

fn trusted_image(root: &Path, relative: &Path, hash: &str, name: &str) -> Result<Vec<u8>> {
    let path = resolve_file(root, &root.join(relative))?;
    ensure!(path.is_file(), "expected a managed assembly file");
    let mut image = Vec::new();
    File::open(&path)?
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut image)?;
    ensure!(
        image.len() as u64 <= MAX_SOURCE_BYTES,
        "managed assembly exceeds {MAX_SOURCE_BYTES} bytes"
    );
    ensure!(
        digest(&image).eq_ignore_ascii_case(hash),
        "untrusted assembly for {name}"
    );
    Ok(image)
}

fn dependency_directory(
    config: &ManagedConfig,
    name: &str,
    root: &Path,
) -> Result<Option<tempfile::TempDir>> {
    let Some(files) = config
        .dependencies
        .get(name)
        .filter(|files| !files.is_empty())
    else {
        return Ok(None);
    };
    let directory = tempfile::tempdir()?;
    let base = directory.path();
    let libraries = base.join("lib");
    std::fs::create_dir(&libraries)?;
    for (file, hash) in files {
        let image = trusted_image(root, Path::new(file), hash, name)?;
        File::create_new(libraries.join(file))?.write_all(&image)?;
    }
    let core = "CitizenFX.Core.Server.dll";
    let filename = config
        .host
        .file_name()
        .context("missing managed host file")?;
    std::fs::copy(&config.host, base.join(filename))?;
    std::fs::copy(config.host.with_file_name(core), base.join(core))?;
    Ok(Some(directory))
}

pub(super) fn start(
    config: Option<&ManagedConfig>,
    name: &str,
    scripts: &mut StartupScripts<'_>,
    resources: &ScriptResources,
    state: &SharedStartupState,
) -> Result<Option<Host>> {
    let definition = scripts.definition;
    let mut selected = None;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        let dll = script.to_ascii_lowercase().ends_with(".dll");
        if !dll && (!script.contains(['*', '?']) || script.ends_with(".lua")) {
            continue;
        }
        ensure!(
            !dll || assembly(script),
            "unsupported managed server runtime script {script}"
        );
        let (root, paths) = scripts.paths(resources, script)?;
        ensure!(!dll || !paths.is_empty(), "no assemblies matched {script}");
        for relative in paths.iter() {
            if !assembly(&relative.to_string_lossy()) {
                continue;
            }
            let v2 = !definition.metadata.entries(b"mono_rt2").is_empty();
            ensure!(!v2 || config.is_some(), "mono_rt2 is unsupported");
            let config = config.with_context(|| {
                format!("resource {name} requires the managed server runtime ({script})")
            })?;
            let hash = config
                .assemblies
                .get(name)
                .with_context(|| format!("no trusted assembly configured for {name}"))?;
            ensure!(
                selected.is_none(),
                "only one managed assembly per resource is supported"
            );
            ensure!(!script.starts_with('@'), "managed assemblies must be local");
            let image = trusted_image(&root, relative, hash, name)?;
            if v2 {
                eprintln!(
                    "[script:{name}] mono_rt2 support ended on 2026-06-30, skipped loading {}",
                    relative.display()
                );
                continue;
            }
            selected = Some((config, image));
        }
    }
    let Some((config, image)) = selected else {
        return Ok(None);
    };
    let dependencies = dependency_directory(config, name, &definition.root)?;
    let (host, log) = Host::launch(&config.host, image, name, dependencies, state)?;
    for line in log.lines() {
        crate::console::managed(name, line);
    }
    Ok(Some(host))
}

pub(super) struct Host {
    _dependencies: Option<tempfile::TempDir>,
    child: Child,
    input: mpsc::SyncSender<String>,
    output: mpsc::Receiver<Result<Reply>>,
    incoming: String,
    outgoing: String,
    active: bool,
    sent: Option<Instant>,
    next_tick: Instant,
    deadline_cache: Option<std::rc::Rc<super::tick_queue::HostDeadline>>,
}

struct Reply {
    active: bool,
    log: String,
    events: String,
}

fn convar(state: &SharedStartupState, owner: &str, query: &str) -> Result<Option<Vec<u8>>> {
    let (kind, encoded) = query
        .split_once(' ')
        .context("invalid managed convar request")?;
    let name = STANDARD.decode(encoded)?;
    let name = std::str::from_utf8(&name)?
        .split('\0')
        .next()
        .unwrap_or_default();
    if private_convar(name) {
        return Ok(None);
    }
    let state = StartupState::read(state);
    let Some(value) = state.script_convar(owner, name.as_bytes()) else {
        return Ok(None);
    };
    let value = value.split(|&byte| byte == 0).next().unwrap_or_default();
    Ok(match kind {
        "s" => Some(value.to_vec()),
        "i" => parse_integer(value).map(|v| v.to_le_bytes().to_vec()),
        "f" => parse_float(value).map(|v| v.to_le_bytes().to_vec()),
        _ => anyhow::bail!("invalid managed convar type"),
    })
}

impl Host {
    pub(super) fn launch(
        executable: &Path,
        image: Vec<u8>,
        name: &str,
        dependencies: Option<tempfile::TempDir>,
        state: &SharedStartupState,
    ) -> Result<(Self, String)> {
        ensure!(executable.is_absolute(), "managed host must be absolute");
        let mut command = Command::new(executable);
        command.arg(name);
        if let Some(directory) = &dependencies {
            command.arg(directory.path());
        }
        command.env_clear();
        #[cfg(windows)]
        command.env(
            "SystemRoot",
            std::env::var_os("SystemRoot").context("missing Windows system root")?,
        );
        let (input, requests) = mpsc::sync_channel(1);
        let (sender, output) = mpsc::sync_channel(1);
        let mut host = Self {
            _dependencies: dependencies,
            input,
            output,
            incoming: String::new(),
            outgoing: String::new(),
            active: false,
            sent: None,
            next_tick: Instant::now(),
            deadline_cache: None,
            child: command
                .current_dir(
                    executable
                        .parent()
                        .context("missing managed host directory")?,
                )
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("could not launch managed host")?,
        };
        let mut input = host.child.stdin.take().context("missing managed input")?;
        let mut output =
            BufReader::new(host.child.stdout.take().context("missing managed output")?);
        let state = state.clone();
        let owner = name.to_owned();
        thread::Builder::new().spawn(move || {
            let mut exchange = || -> Result<()> {
                input.write_all(&(image.len() as u32).to_le_bytes())?;
                input.write_all(&image)?;
                loop {
                    let mut reply = String::new();
                    output.by_ref().take(98304).read_line(&mut reply)?;
                    ensure!(reply.ends_with('\n'), "missing or oversized managed reply");
                    let reply = reply.trim_end_matches(['\r', '\n']);
                    if let Some(query) = reply.strip_prefix("CONVAR ") {
                        if let Some(bytes) = convar(&state, &owner, query)? {
                            input.write_all(&i32::try_from(bytes.len())?.to_le_bytes())?;
                            input.write_all(&bytes)?;
                        } else {
                            input.write_all(&(-1i32).to_le_bytes())?;
                        }
                        continue;
                    }
                    let (status, encoded) =
                        reply.split_once(' ').context("invalid managed reply")?;
                    ensure!(
                        matches!(status, "OK" | "TICK"),
                        "managed host failed: {reply}"
                    );
                    let (encoded, events) = encoded.split_once(' ').unwrap_or((encoded, ""));
                    let log = String::from_utf8(STANDARD.decode(encoded)?)?;
                    let reply = Reply {
                        active: status == "TICK",
                        log,
                        events: events.to_owned(),
                    };
                    if sender.send(Ok(reply)).is_err() {
                        return Ok(());
                    }
                    let Ok(batch) = requests.recv() else {
                        return Ok(());
                    };
                    if batch.is_empty() {
                        input.write_all(&[1])?;
                    } else {
                        input.write_all(&[2])?;
                        input.write_all(&(batch.len() as u32).to_le_bytes())?;
                        input.write_all(batch.as_bytes())?;
                    }
                }
            };
            if let Err(error) = exchange() {
                let _ = sender.send(Err(error));
            }
        })?;
        let reply = host
            .output
            .recv_timeout(Duration::from_secs(5))
            .context("managed startup did not complete")??;
        host.active = reply.active;
        host.outgoing = reply.events;
        host.next_tick = Instant::now();
        Ok((host, reply.log))
    }

    pub(super) fn take_events(&mut self, resource: &str) -> Option<String> {
        if self.outgoing.is_empty() {
            return None;
        }
        let sender = STANDARD.encode(resource);
        let mut batch = String::new();
        for event in std::mem::take(&mut self.outgoing).split(',') {
            if batch.len() + sender.len() + event.len() + 2 > 65536 {
                eprintln!("Managed event batch too large for {resource:?}");
                break;
            }
            if !batch.is_empty() {
                batch.push(',');
            }
            batch.push_str(&sender);
            batch.push(':');
            batch.push_str(event);
        }
        (!batch.is_empty()).then_some(batch)
    }

    pub(super) fn attach(&mut self, cache: &std::rc::Rc<super::tick_queue::HostDeadline>) {
        self.deadline_cache = Some(cache.clone());
    }

    pub(super) fn enqueue(&mut self, batch: &str) -> bool {
        if self.incoming.len() + batch.len() + usize::from(!self.incoming.is_empty()) > 65536 {
            return false;
        }
        if !self.incoming.is_empty() {
            self.incoming.push(',');
        }
        self.incoming.push_str(batch);
        if !self.active {
            if let Some(cache) = &self.deadline_cache {
                cache.invalidate();
            }
            self.next_tick = Instant::now();
            self.active = true;
        }
        true
    }

    pub(super) fn sleeping(&self) -> bool {
        !self.active && self.outgoing.is_empty()
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.active.then_some(self.next_tick)
    }

    pub(super) fn tick(&mut self) -> Result<Option<String>> {
        if !self.active {
            return Ok(None);
        }
        if let Some(cache) = &self.deadline_cache {
            cache.invalidate();
        }
        let mut result = None;
        if let Some(sent) = self.sent {
            match self.output.try_recv() {
                Ok(reply) => {
                    let reply = reply?;
                    self.active = reply.active || !self.incoming.is_empty();
                    self.outgoing = reply.events;
                    self.sent = None;
                    result = Some(reply.log);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ensure!(
                        sent.elapsed() < Duration::from_secs(1),
                        "managed tick timed out"
                    );
                    return Ok(None);
                }
                Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("managed host disconnected"),
            }
        }
        let now = Instant::now();
        if self.active && now >= self.next_tick {
            self.input
                .try_send(std::mem::take(&mut self.incoming))
                .context("sending managed tick")?;
            self.sent = Some(now);
            let interval = Duration::from_millis(50);
            self.next_tick += interval;
            if self.next_tick <= now {
                self.next_tick = now + interval;
            }
        }
        Ok(result)
    }

    pub(super) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn managed_convar_reads_apply_owner_permissions_and_private_names() -> Result<()> {
    use crate::config::ServerConfig;

    let state = StartupState::new(&ServerConfig::default());
    {
        let mut settings = StartupState::write(&state);
        settings.set_convar(b"vmenu_label", b"allowed\0ignored");
        settings.grant_convar_read("demo", b"vmenu_label");
        settings.set_convar(b"rcon_password", b"fixture");
        assert!(settings.convar(b"rcon_password").is_some());
    }
    let read = |owner, key| convar(&state, owner, &format!("s {}", STANDARD.encode(key)));
    assert_eq!(read("demo", "VMENU_label")?, Some(b"allowed".to_vec()));
    assert_eq!(read("peer", "VMENU_label")?, None);
    assert_eq!(read("demo", "RCON_PASSWORD\0suffix")?, None);
    Ok(())
}
