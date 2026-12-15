mod callbacks;

use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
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
use crate::server::{PlayerSnapshot, ScriptWorld, Sessions};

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
        let relative = Path::new(file);
        let filename = relative.file_name().context("missing dependency name")?;
        let image = trusted_image(root, relative, hash, name)?;
        File::create_new(libraries.join(filename))?.write_all(&image)?;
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
    let queries = Queries {
        root: (!super::protected_resource(definition)?).then(|| definition.root.clone()),
        sessions: resources.players.sessions(),
        world: resources.state_bags.world.clone(),
        ..Default::default()
    };
    let (host, log) = Host::launch(&config.host, image, name, dependencies, state, queries)?;
    for line in log.lines() {
        crate::console::managed(name, line);
    }
    Ok(Some(host))
}

pub(super) struct Host {
    pending_http: callbacks::Pending,
    script_calls: mpsc::Receiver<callbacks::ScriptCall>,
    script_vm: Option<mlua::WeakLua>,
    _dependencies: Option<tempfile::TempDir>,
    child: Child,
    input: mpsc::SyncSender<String>,
    output: mpsc::Receiver<Result<Reply>>,
    incoming: String,
    outgoing: String,
    commands: Vec<(String, bool)>,
    changed: Vec<Vec<u8>>,
    callbacks: Vec<callbacks::Operation>,
    active: bool,
    sent: Option<Instant>,
    next_tick: Instant,
    deadline_cache: Option<std::rc::Rc<super::tick_queue::HostDeadline>>,
}

struct Reply {
    active: bool,
    log: String,
    events: String,
    commands: Vec<(String, bool)>,
    changed: Vec<Vec<u8>>,
    callbacks: Vec<callbacks::Operation>,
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

#[derive(Default)]
pub(super) struct Queries {
    root: Option<PathBuf>,
    sessions: Option<Sessions>,
    pub(super) world: ScriptWorld,
    snapshot: Vec<PlayerSnapshot>,
    watch: ConvarWatch,
    commands: Vec<(String, bool)>,
    changed: Vec<Vec<u8>>,
    callbacks: Vec<callbacks::Operation>,
}

impl Queries {
    fn answer(
        &mut self,
        state: &SharedStartupState,
        owner: &str,
        convar_read: bool,
        query: &str,
    ) -> Result<Option<Vec<u8>>> {
        Ok(if convar_read {
            convar(state, owner, query)?
        } else if let Some(encoded) = query.strip_prefix("replicate ") {
            let data = String::from_utf8(STANDARD.decode(encoded)?)?;
            let (name, value) = data.split_once('\0').context("invalid replicated convar")?;
            ensure!(
                self.changed.len() < 1024,
                "managed convar write limit exceeded"
            );
            let mut state = StartupState::write(state);
            if !name.is_empty()
                && state.can_read_convar(Some(owner), name.as_bytes())
                && let Some(key) = state.update_convar(
                    name.as_bytes(),
                    value.as_bytes(),
                    crate::config::ConvarMode::Replicated,
                )
            {
                self.changed.push(key);
            }
            None
        } else if let Some(op) = callbacks::Operation::parse(query)? {
            ensure!(self.callbacks.len() < 256, "managed callback queue full");
            self.callbacks.push(op);
            None
        } else if query == "timer " {
            Some(
                (crate::SERVER_START.elapsed().as_millis() as i64)
                    .to_le_bytes()
                    .to_vec(),
            )
        } else if query == "recording " {
            StartupState::read(state)
                .profiler
                .recording()
                .then(Vec::new)
        } else if let Some(encoded) = query.strip_prefix("enter ") {
            let name = String::from_utf8(STANDARD.decode(encoded)?)?;
            StartupState::write(state).profiler.enter(owner, &name);
            None
        } else if query == "exit " {
            StartupState::write(state).profiler.exit(owner);
            None
        } else if let Some(encoded) = query.strip_prefix("command ") {
            let data = String::from_utf8(STANDARD.decode(encoded)?)?;
            let (flag, name) = data.split_at_checked(1).context("invalid command flag")?;
            ensure!(
                matches!(flag, "0" | "1")
                    && !name.is_empty()
                    && name.len() <= 256
                    && !name.contains('\0')
                    && self.commands.len() < 256,
                "invalid managed command"
            );
            self.commands.push((name.to_owned(), flag == "1"));
            Some(Vec::new())
        } else if query.starts_with("watch ")
            || query.starts_with("unwatch ")
            || query.starts_with("changes ")
        {
            Some(self.watch.request(state, owner, query)?)
        } else {
            self.read(query)?
        })
    }

    fn read(&mut self, query: &str) -> Result<Option<Vec<u8>>> {
        let (kind, encoded) = query.split_once(' ').context("invalid managed query")?;
        let bytes = STANDARD.decode(encoded)?;
        let name = std::str::from_utf8(&bytes)?;
        Ok(match kind {
            "file" => self.root.as_deref().and_then(|root| {
                super::natives::resource_files::read_file(root, name)
                    .filter(|data| data.len() as u64 <= MAX_SOURCE_BYTES)
            }),
            "count" => {
                self.snapshot = self
                    .sessions
                    .as_ref()
                    .map_or_else(Vec::new, Sessions::player_snapshot);
                Some((self.snapshot.len() as i32).to_le_bytes().to_vec())
            }
            "index" => name
                .parse::<usize>()
                .ok()
                .and_then(|index| self.snapshot.get(index))
                .and_then(PlayerSnapshot::id)
                .map(|id| id.to_string().into_bytes()),
            "player" => name
                .parse()
                .ok()
                .and_then(|id| self.sessions.as_ref()?.player_name(id))
                .map(String::into_bytes),
            "publish" | "store" => {
                let mut fields = name.splitn(3, '\0');
                let bag = fields.next().unwrap_or_default().as_bytes();
                let key = fields.next().context("missing state key")?.as_bytes();
                let (tag, text) = fields
                    .next()
                    .and_then(|field| field.split_at_checked(1))
                    .context("missing managed state value")?;
                let data = match tag {
                    "n" => vec![0xc0],
                    "s" => rmp_serde::to_vec(text)?,
                    "t" | "f" => rmp_serde::to_vec(&(tag == "t"))?,
                    "i" => rmp_serde::to_vec(&text.parse::<i64>()?)?,
                    "d" => rmp_serde::to_vec(&text.parse::<f64>()?)?,
                    "r" => rmp_serde::to_vec(&text.parse::<f32>()?)?,
                    _ => anyhow::bail!("unknown managed state value"),
                };
                (self.world.can_set_state_bag(bag, key, &data)
                    && self.world.set_state_bag(bag, key, &data, kind == "publish"))
                .then(Vec::new)
            }
            "bag" | "has" => {
                let (bag, key) = name.split_once('\0').context("missing state key")?;
                let Some(data) = self.world.state_bag_value(bag.as_bytes(), key.as_bytes()) else {
                    return Ok(None);
                };
                if data == [0xc0] {
                    return Ok(None);
                }
                if kind == "has" {
                    return Ok(Some(Vec::new()));
                }
                let mut output = Vec::new();
                match rmpv::decode::read_value(&mut data.as_slice())? {
                    rmpv::Value::String(value) => {
                        output.push(1);
                        output.extend_from_slice(value.as_bytes());
                    }
                    rmpv::Value::Integer(value) => {
                        if let Some(value) = value.as_i64() {
                            if let Ok(value) = i32::try_from(value) {
                                output.push(2);
                                output.extend(value.to_le_bytes());
                            } else {
                                output.push(6);
                                output.extend(value.to_le_bytes());
                            }
                        } else {
                            output.push(0);
                        }
                    }
                    rmpv::Value::Boolean(value) => output.extend([3, u8::from(value)]),
                    rmpv::Value::F64(value) => {
                        output.push(4);
                        output.extend(value.to_le_bytes());
                    }
                    rmpv::Value::F32(value) => {
                        output.push(5);
                        output.extend(value.to_le_bytes());
                    }
                    _ => output.push(0),
                }
                Some(output)
            }
            _ => anyhow::bail!("unknown managed query"),
        })
    }
}

#[derive(Default)]
struct ConvarWatch {
    changes: Option<tokio::sync::broadcast::Receiver<Vec<u8>>>,
    patterns: std::collections::BTreeMap<i32, Vec<u8>>,
    next: i32,
}

impl ConvarWatch {
    fn request(&mut self, state: &SharedStartupState, owner: &str, query: &str) -> Result<Vec<u8>> {
        use tokio::sync::broadcast::error::TryRecvError;
        let (kind, encoded) = query
            .split_once(' ')
            .context("missing listener arguments")?;
        let data = STANDARD.decode(encoded)?;
        match kind {
            "watch" => {
                ensure!(self.patterns.len() < 1024, "managed listener limit reached");
                self.next = self.next.checked_add(1).context("listener ID overflow")?;
                self.changes
                    .get_or_insert_with(|| StartupState::read(state).convar_changes.subscribe());
                self.patterns.insert(self.next, data);
                Ok(self.next.to_le_bytes().to_vec())
            }
            "unwatch" => {
                self.patterns
                    .remove(&std::str::from_utf8(&data)?.parse::<i32>()?);
                if self.patterns.is_empty() {
                    self.changes = None;
                }
                Ok(Vec::new())
            }
            "changes" => {
                let mut out = Vec::new();
                let Some(changes) = &mut self.changes else {
                    return Ok(out);
                };
                for _ in 0..256 {
                    let name = match changes.try_recv() {
                        Ok(name) => name,
                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                        Err(TryRecvError::Lagged(_)) => {
                            anyhow::bail!("managed convar queue overflow")
                        }
                    };
                    if private_convar(std::str::from_utf8(&name).unwrap_or_default())
                        || StartupState::read(state)
                            .script_convar(owner, &name)
                            .is_none()
                    {
                        continue;
                    }
                    for (&cookie, pattern) in &self.patterns {
                        if pattern.split(|b| matches!(b, b' ' | b'+')).any(|part| {
                            super::natives::convar_listeners::matches_alternative(part, &name)
                        }) {
                            ensure!(
                                out.len() + name.len() + 8 <= MAX_SOURCE_BYTES as usize,
                                "managed convar batch too large"
                            );
                            out.extend(cookie.to_le_bytes());
                            out.extend((name.len() as i32).to_le_bytes());
                            out.extend(&name);
                        }
                    }
                }
                Ok(out)
            }
            _ => anyhow::bail!("invalid listener request"),
        }
    }
}

impl Host {
    pub(super) fn launch(
        executable: &Path,
        image: Vec<u8>,
        name: &str,
        dependencies: Option<tempfile::TempDir>,
        state: &SharedStartupState,
        mut queries: Queries,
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
        let (script, script_calls) = mpsc::sync_channel(1);
        let mut host = Self {
            script_calls,
            script_vm: None,
            pending_http: Default::default(),
            callbacks: Vec::new(),
            _dependencies: dependencies,
            input,
            output,
            incoming: String::new(),
            outgoing: String::new(),
            commands: Vec::new(),
            changed: Vec::new(),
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
                let mut started = false;
                loop {
                    let mut reply = String::new();
                    output.by_ref().take(98304).read_line(&mut reply)?;
                    ensure!(reply.ends_with('\n'), "missing or oversized managed reply");
                    let reply = reply.trim_end_matches(['\r', '\n']);
                    if let Some(query) = reply
                        .strip_prefix("CONVAR ")
                        .or_else(|| reply.strip_prefix("QUERY "))
                    {
                        let answer = if query.starts_with("save ") && queries.root.is_none() {
                            None
                        } else if query.starts_with("kvp_") || query.starts_with("save ") {
                            ensure!(started, "managed script request requires the first tick");
                            callbacks::ScriptCall::request(&script, query)?
                        } else {
                            queries.answer(&state, &owner, reply.starts_with("CONVAR "), query)?
                        };
                        if let Some(bytes) = answer {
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
                        commands: std::mem::take(&mut queries.commands),
                        changed: std::mem::take(&mut queries.changed),
                        callbacks: std::mem::take(&mut queries.callbacks),
                    };
                    if sender.send(Ok(reply)).is_err() {
                        return Ok(());
                    }
                    started = true;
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
        host.callbacks = reply.callbacks;
        host.changed = reply.changed;
        host.commands = reply.commands;
        host.outgoing = reply.events;
        host.next_tick = Instant::now();
        Ok((host, reply.log))
    }

    pub(super) fn take_changes(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.changed)
    }

    pub(super) fn apply_callbacks(
        &mut self,
        resource: &std::rc::Rc<super::StartedResource>,
        registry: &ScriptResources,
        commands: &mut Vec<String>,
    ) -> Result<()> {
        if self.script_vm.is_none() {
            self.script_vm = resource.lua.as_ref().map(mlua::Lua::weak);
        }
        for op in self.callbacks.drain(..) {
            self.pending_http.apply(resource, op, commands)?;
        }
        for (command, restricted) in self.commands.drain(..) {
            let lua = resource.lua.as_ref().context("missing command VM")?;
            let weak = std::rc::Rc::downgrade(resource);
            let name = STANDARD.encode(&command);
            let callback =
                lua.create_function(move |_, (source, args, raw): (u16, Vec<String>, String)| {
                    let mut frame = format!(":{name}:{source}:{}", STANDARD.encode(raw));
                    for arg in args {
                        frame.push(':');
                        frame.push_str(&STANDARD.encode(arg));
                    }
                    if let Some(resource) = weak.upgrade()
                        && let Some(host) = resource
                            .managed
                            .try_borrow_mut()
                            .map_err(mlua::Error::external)?
                            .as_mut()
                        && !host.enqueue(&frame)
                    {
                        return Err(mlua::Error::runtime("managed command queue full"));
                    }
                    Ok(())
                })?;
            registry
                .admin
                .register(&resource.name, &command, restricted, callback);
        }
        Ok(())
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
        !self.active
            && self.callbacks.is_empty()
            && self.outgoing.is_empty()
            && self.changed.is_empty()
            && self.commands.is_empty()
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
            if let Ok(call) = self.script_calls.try_recv() {
                let lua = self
                    .script_vm
                    .as_ref()
                    .and_then(mlua::WeakLua::try_upgrade)
                    .context("missing managed script VM")?;
                call.resolve(&lua)?;
                self.next_tick = Instant::now();
            }
            match self.output.try_recv() {
                Ok(reply) => {
                    let reply = reply?;
                    self.active = reply.active || !self.incoming.is_empty();
                    self.callbacks.extend(reply.callbacks);
                    self.changed.extend(reply.changed);
                    self.commands.extend(reply.commands);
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
