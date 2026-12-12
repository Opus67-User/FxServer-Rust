use std::{
    cell::Cell,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use super::{ResourceDefinition, ScriptResources, read_source, resolve_file, startup_script_paths};

use crate::config::{SharedStartupState, StartupState};
use mlua::{Function, Lua};
use sha2::{Digest, Sha256};

pub(super) struct Host {
    child: Child,
    pipe: Rc<Pipe>,
    initial: Option<Vec<u8>>,
    registrations: Option<String>,
    callbacks: Option<(Function, Function)>,
}

struct Pipe {
    input: mpsc::SyncSender<Vec<u8>>,
    output: mpsc::Receiver<Vec<u8>>,
    timers: Cell<bool>,
    failed: Cell<bool>,
    started: Cell<bool>,
    busy: Cell<bool>,
}

pub(super) fn script_digest(source: &[u8]) -> String {
    use std::fmt::Write;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(source) {
        write!(digest, "{byte:02x}").expect("writing to a string cannot fail");
    }
    digest
}

pub(super) fn javascript(path: &str) -> bool {
    [".js", ".cjs", ".mjs"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

pub(super) fn check_runtime(enabled: bool, name: &str, system: bool, script: &str) -> Result<()> {
    let kind = if system {
        "system resource"
    } else {
        "resource"
    };
    if javascript(script) {
        ensure!(
            enabled,
            "{kind} {name} requires the JavaScript server runtime ({script})"
        );
        ensure!(
            script.ends_with(".js"),
            "unsupported Node module format: {script}"
        );
    }
    Ok(())
}

pub(super) struct Runtime<'a> {
    pub(super) database_url: Option<&'a str>,
    pub(super) default: &'a Path,
    pub(super) versions: &'a std::collections::BTreeMap<String, std::path::PathBuf>,
}

pub(super) fn start(
    runtime: Option<Runtime<'_>>,
    digest: Option<&str>,
    local_oxmysql: bool,
    state: &SharedStartupState,
    name: &str,
    definition: &ResourceDefinition,
    resources: &ScriptResources,
) -> Result<Option<Host>> {
    let mut scripts = Vec::new();
    let mut bytes = 0;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        if script.ends_with(".lua") || (!javascript(script) && !script.contains(['*', '?'])) {
            continue;
        }
        let (root, paths) = startup_script_paths(resources, &definition.root, script)?;
        ensure!(
            !javascript(script) || !paths.is_empty(),
            "no scripts matched {script}"
        );
        for relative in paths {
            let filename = relative.to_string_lossy();
            if script.contains(['*', '?']) {
                check_runtime(runtime.is_some(), name, definition.system, &filename)?;
            }
            if !javascript(&filename) {
                continue;
            }
            let file = resolve_file(&root, &root.join(&relative))?;
            let source = read_source(&file, "JavaScript", 4 * 1024 * 1024)?;
            bytes += source.len();
            ensure!(
                bytes <= 8 * 1024 * 1024 && scripts.len() < 256,
                "JavaScript resource source limit exceeded"
            );
            scripts.push((
                filename.into_owned(),
                String::from_utf8(source).context("JavaScript must be UTF-8")?,
            ));
        }
    }
    let core = local_oxmysql && name == "ox_core";
    let digest = if core {
        const CORE_HASH: &str = "8b459e8452aa7f82da9166b01d73ffdca77c90dca226701cff34d68568ddb3d6";
        ensure!(
            digest.is_none_or(|pin| pin.eq_ignore_ascii_case(CORE_HASH)),
            "Ox Core requires the reviewed 1.5.14 bundle"
        );
        Some(CORE_HASH)
    } else {
        digest
    };
    let mut modules = std::collections::BTreeMap::new();
    let declarations = definition.metadata.entries(b"node_module");
    let discover = declarations.is_empty() && !scripts.is_empty() && digest.is_none();
    let mut patterns = declarations
        .iter()
        .map(|value| std::str::from_utf8(value).context("invalid Node module path"))
        .collect::<Result<Vec<_>>>()?;
    if discover {
        patterns.push("node_modules/**/*");
    }
    for pattern in patterns {
        ensure!(
            digest.is_none(),
            "pinned Node resources cannot load additional modules"
        );
        let root = &definition.root;
        let paths = super::manifest::file_paths(root, pattern)?;
        ensure!(
            discover || !paths.is_empty(),
            "no modules matched {pattern}"
        );
        for relative in paths {
            let key = relative
                .to_str()
                .context("invalid module filename")?
                .replace('\\', "/");
            if ![".js", ".cjs", ".json"]
                .iter()
                .any(|suffix| key.ends_with(suffix))
            {
                ensure!(discover, "unsupported Node module {key}");
                continue;
            }
            if modules.contains_key(&key) {
                continue;
            }
            let file = resolve_file(root, &root.join(&relative))?;
            let source = read_source(&file, "Node module", 4 * 1024 * 1024)?;
            bytes += source.len();
            ensure!(
                bytes <= 8 * 1024 * 1024 && scripts.len() + modules.len() < 256,
                "JavaScript resource source limit exceeded"
            );
            modules.insert(
                key,
                String::from_utf8(source).context("Node module must be UTF-8")?,
            );
        }
    }
    let database = local_oxmysql && name == "oxmysql";
    if database {
        ensure!(
            digest.is_some_and(|value| value.eq_ignore_ascii_case(crate::config::OXMYSQL_HASH)),
            "local_oxmysql requires the reviewed OxMySQL 2.14.4 bundle"
        );
    }
    if scripts.is_empty() && !database && !core {
        return Ok(None);
    }
    if let Some(expected) = digest {
        ensure!(
            scripts.len() == 1,
            "Node module profile requires one script in {name}"
        );
        let actual = script_digest(scripts[0].1.as_bytes());
        ensure!(
            actual.eq_ignore_ascii_case(expected),
            "Node script SHA-256 mismatch in {name}"
        );
    }
    let state = StartupState::read(state);
    let mut convars = state.replicated_convars();
    convars.retain(|key, _| state.can_read_convar(Some(name), key.as_bytes()));
    if core {
        ensure!(
            state.text_convar("sv_lan") == "true",
            "Ox Core requires local LAN mode"
        );
        convars.insert("sv_lan".into(), "1".into());
    }
    drop(state);
    let version = definition
        .metadata
        .entries(b"version")
        .first()
        .and_then(|value| std::str::from_utf8(value).ok());
    let input = if database || core {
        let url = std::env::var("FXSERVER_OXMYSQL_URL")
            .ok()
            .or_else(|| runtime.as_ref()?.database_url.map(str::to_owned))
            .context("local_oxmysql requires FXSERVER_OXMYSQL_URL or mysql_connection_string")?;
        if core {
            serde_json::to_vec(&(name, scripts, false, convars, version, modules, url))?
        } else {
            serde_json::to_vec(&(&scripts[0].1, url))?
        }
    } else {
        serde_json::to_vec(&(name, scripts, digest.is_some(), convars, version, modules))?
    };
    let runtime = runtime.context("missing node_executable")?;
    let selected = definition
        .metadata
        .entries(b"node_version")
        .first()
        .filter(|_| !database && !core)
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|version| runtime.versions.get_key_value(version));
    let executable = selected.map_or(runtime.default, |(_, path)| path.as_path());
    ensure!(executable.is_absolute(), "node_executable must be absolute");
    let mut command = Command::new(executable);
    command.env_clear();
    #[cfg(windows)]
    command.env(
        "SystemRoot",
        std::env::var_os("SystemRoot").context("missing Windows system root")?,
    );
    command.args(["--permission", "--max-old-space-size=64", "--no-addons"]);
    let runner = if database {
        command.arg("--allow-net");
        concat!(
            include_str!("local_database.js"),
            include_str!("oxmysql.js")
        )
    } else if core {
        command.arg("--allow-net");
        concat!(
            include_str!("local_database.js"),
            include_str!("oxcore.js"),
            include_str!("node.js")
        )
    } else {
        include_str!("node.js")
    };
    command.args(["-e", runner]);
    if let Some((version, _)) = selected {
        command.arg(version);
    }
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("could not launch Node")?;
    let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let (output_tx, output_rx) = mpsc::sync_channel(1);
    let mut host = Host {
        child,
        pipe: Rc::new(Pipe {
            input: input_tx,
            output: output_rx,
            timers: Cell::new(false),
            failed: Cell::new(false),
            started: Cell::new(false),
            busy: Cell::new(false),
        }),
        registrations: None,
        initial: None,
        callbacks: None,
    };
    let mut stdin = host.child.stdin.take().context("missing Node input")?;
    let mut stdout = BufReader::new(host.child.stdout.take().context("missing Node output")?);
    thread::Builder::new().spawn(move || {
        while let Ok(message) = input_rx.recv() {
            if message.is_empty()
                || stdin
                    .write_all(&message)
                    .and_then(|_| stdin.write_all(b"\n"))
                    .is_err()
            {
                break;
            }
            let mut line = Vec::new();
            if stdout
                .by_ref()
                .take(1024 * 1024)
                .read_until(b'\n', &mut line)
                .is_err()
                || !line.ends_with(b"\n")
                || output_tx.send(line).is_err()
            {
                break;
            }
        }
    })?;
    if core {
        host.initial = Some(input);
    } else {
        host.registrations = Some(
            host.pipe
                .exchange(input, None)
                .context("Node failed during startup")?,
        );
    }
    Ok(Some(host))
}

impl Pipe {
    fn exchange(&self, message: Vec<u8>, handler: Option<&Function>) -> Result<String> {
        ensure!(
            !self.failed.get() && !self.busy.replace(true),
            "Node host unavailable"
        );
        let result = self.run(message, handler);
        self.busy.set(false);
        self.failed.set(result.is_err());
        result
    }

    fn run(&self, mut message: Vec<u8>, handler: Option<&Function>) -> Result<String> {
        let deadline = Instant::now() + Duration::from_secs(if self.started.get() { 1 } else { 5 });
        for _ in 0..256 {
            self.input.try_send(message).context("sending Node input")?;
            let response = self
                .output
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .context("waiting for Node response")?;
            let json: serde_json::Value = serde_json::from_slice(&response)?;
            if json[0] == "ready" {
                self.started.set(true);
                self.timers
                    .set(json[2].as_bool().context("invalid Node timer state")?);
                return Ok(json[1].to_string());
            }
            let handler = handler.context("Node bridge requires a started Lua runtime")?;
            message = handler
                .call::<String>(std::str::from_utf8(&response)?)?
                .into_bytes();
        }
        anyhow::bail!("Node callback request limit exceeded")
    }
}

impl Host {
    pub(super) fn bind(&mut self, lua: &Lua) -> Result<()> {
        let pipe = Rc::downgrade(&self.pipe);
        let initial = Cell::new(self.initial.take());
        let dispatch = lua.create_function(move |_, (message, request): (String, Function)| {
            let pipe = pipe
                .upgrade()
                .ok_or_else(|| mlua::Error::runtime("Node host stopped"))?;
            let message = initial.take().unwrap_or_else(|| message.into_bytes());
            pipe.exchange(message, Some(&request))
                .map_err(mlua::Error::external)
        })?;
        self.callbacks = Some(
            lua.load(include_str!("node.lua"))
                .set_name("Node bridge")
                .call((dispatch, self.registrations.as_deref()))?,
        );
        Ok(())
    }

    pub(super) fn tick(&self) -> Option<impl FnOnce() -> Result<()> + use<>> {
        if !self.pipe.timers.get() {
            return None;
        }
        let pipe = Rc::clone(&self.pipe);
        let (handler, settle) = self.callbacks.clone()?;
        Some(move || {
            let completed = pipe.exchange(b"null".to_vec(), Some(&handler))?;
            if completed != "[]"
                && let Err(error) = settle.call::<()>(completed)
            {
                pipe.failed.set(true);
                return Err(error.into());
            }
            Ok(())
        })
    }

    pub(super) fn exited(&mut self) -> bool {
        self.pipe.failed.get() || !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.pipe.failed.set(true);
        if let Some((_, settle)) = self.callbacks.take()
            && let Some(_owner) = settle.weak_lua().try_upgrade()
            && let Err(error) = settle.call::<()>(())
        {
            eprintln!("Could not cancel pending Node exports: {error:#}");
        }
        if self.pipe.input.try_send(Vec::new()).is_ok() {
            let deadline = Instant::now() + Duration::from_millis(250);
            while Instant::now() < deadline {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
