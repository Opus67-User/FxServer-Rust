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

use super::{
    ResourceDefinition, ScriptResources, natives, read_source, resolve_file, startup_script_paths,
};

use crate::config::{SharedStartupState, StartupState};
use mlua::{Function, Lua};
use sha2::{Digest, Sha256};

pub(super) struct Host {
    child: Child,
    pipe: Rc<Pipe>,
    initial: Option<Vec<u8>>,
    registrations: Option<String>,
    callbacks: Option<(Function, Function)>,
    core: bool,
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

fn ox_lib_modules(root: &Path) -> Result<std::collections::BTreeMap<String, String>> {
    let mut modules = std::collections::BTreeMap::new();
    let mut bundle = Vec::new();
    for file in [
        "Entity-EyEvSWOK.js",
        "Ped-y3ROqPc4.js",
        "callback-Ii_aLvpi.js",
        "remote-class-D9jSi8j1.js",
        "server.js",
        "streaming-Cuw7nJ2T.js",
        "utils-FqvtmpKf.js",
    ] {
        let path = resolve_file(root, &root.join("dist/server").join(file))?;
        let source = read_source(&path, "ox_lib module", 256 * 1024)?;
        bundle.extend_from_slice(file.as_bytes());
        bundle.push(0);
        bundle.extend_from_slice(&source);
        bundle.push(0);
        modules.insert(format!("./{file}"), String::from_utf8(source)?);
    }
    ensure!(
        matches!(
            script_digest(&bundle).as_str(),
            "953af732d188b2d1095b0756e2799e5e52916f83bee04cdc8f32325d9b4b9d4f"
                | "0be8fa8815e2203f705762491c5090fd393e261be27a53786ea7dfe07498518d"
        ),
        "Expected a reviewed ox_lib server bundle"
    );
    let schema = resolve_file(root, &root.join("resource/db.sql"))?;
    let sql = read_source(&schema, "ox_lib schema", 64 * 1024)?;
    ensure!(
        script_digest(&sql) == "cc5509a8ff73b2830df92538a69330f3cfcfab3586609dd5da391879f3b2c60e",
        "Expected the original ox_lib 3.43.2 database schema"
    );
    modules.insert("resource/db.sql".into(), String::from_utf8(sql)?);
    Ok(modules)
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
    let library = name == "ox_lib"
        && scripts.len() == 1
        && scripts[0].0.replace('\\', "/") == "dist/dummy.js"
        && scripts[0].1.trim() == r#"require("./dist/server/server.js");"#;
    let phone = name == "sd-phone"
        && scripts.len() == 4
        && scripts
            .iter()
            .zip([
                (
                    "server/crypto.js",
                    "54673f035365906f12fc7f66e394e9546c139619b87314ebb14ae8391eda86e7",
                ),
                (
                    "server/relay.js",
                    "0a96c1388f268cfc81c49d419979336d3a5dff1c9bb6567a0dfd397bafa5bff9",
                ),
                (
                    "server/upload.js",
                    "2fca8183579cb303a0f21e70e5cd109c27dcc0e2518f5dd0169321aa6e024679",
                ),
                (
                    "server/media/probe.js",
                    "8fbc7b80dc8b0cd5649c2abe97ef5ac3b86ae7073a1968e8dc137fe33a642c42",
                ),
            ])
            .all(|((path, source), (expected_path, expected_digest))| {
                path.replace('\\', "/") == expected_path
                    && script_digest(source.as_bytes()) == expected_digest
            });
    let mut modules = if library {
        ensure!(digest.is_none(), "ox_lib uses its own module pins");
        ox_lib_modules(&definition.root)?
    } else {
        std::collections::BTreeMap::new()
    };
    if phone {
        let name = "server/vendor/bcryptjs.js";
        let root = &definition.root;
        let source = read_source(
            &resolve_file(root, &root.join(name))?,
            "bcrypt module",
            128 * 1024,
        )?;
        ensure!(
            script_digest(&source)
                == "3817cb4670e52fd7f033825a74af5f74db01c43320bf581815b0fadb0dfed391",
            "Expected the reviewed sd-phone bcrypt module"
        );
        modules.insert(name.to_owned(), String::from_utf8(source)?);
    }
    let declarations = definition.metadata.entries(b"node_module");
    ensure!(
        !library || declarations.is_empty(),
        "ox_lib cannot load extra modules"
    );
    let discover =
        !library && !phone && declarations.is_empty() && !scripts.is_empty() && digest.is_none();
    ensure!(
        !phone || declarations.is_empty(),
        "sd-phone cannot load extra modules in the cryptography profile"
    );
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
    if library {
        for key in [
            "sv_stateBagStrictMode",
            "sv_enableNetworkedSounds",
            "sv_enableNetworkedPhoneExplosions",
            "sv_protectServerEntities",
            "sv_enableNetworkedScriptEntityStates",
            "sv_filterRequestControl",
            "sv_scriptHookAllowed",
        ] {
            if let Some(value) = state.script_convar(name, key.as_bytes()) {
                convars.insert(key.to_owned(), String::from_utf8_lossy(value).into_owned());
            }
        }
    }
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
        let native_names: Vec<_> = natives::node_bindings().collect();
        serde_json::to_vec(&(
            name,
            scripts,
            digest.is_some(),
            convars,
            version,
            modules,
            (),
            native_names,
        ))?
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
    let runner = if library {
        let root = &definition.root;
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let path = root.join(format!("ox.db{suffix}"));
            match path.symlink_metadata() {
                Ok(metadata) => ensure!(
                    metadata.is_file() && resolve_file(root, &path)? == path,
                    "Unsafe ox_lib database file"
                ),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
        }
        command.current_dir(root).args([
            "--experimental-vm-modules",
            "--disable-warning=ExperimentalWarning",
            "--allow-fs-read=ox.db",
            "--allow-fs-write=ox.db",
        ]);
        concat!(include_str!("oxlib.js"), include_str!("node.js"))
    } else if database {
        command.args(["--allow-net", "--disable-warning=ExperimentalWarning"]);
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
    } else if phone {
        concat!(include_str!("sdphone.js"), include_str!("node.js"))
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
        core,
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
    if database {
        host.registrations = Some(
            host.pipe
                .exchange(input, None)
                .context("Node failed during startup")?,
        );
    } else {
        host.initial = Some(input);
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
                if let Some(messages) = json[3].as_array() {
                    for entry in messages {
                        if let Some(message) = entry[1].as_str() {
                            match entry[0].as_str() {
                                Some("info") => println!("{message}"),
                                Some("warn") => eprintln!("[WARN] {message}"),
                                Some("error") => eprintln!("[ERROR] {message}"),
                                _ => {}
                            }
                        }
                    }
                }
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
                .call((dispatch, self.registrations.as_deref(), self.core, {
                    let globals = lua.globals();
                    let handlers = lua.create_table()?;
                    for (hash, name, _) in natives::node_bindings() {
                        if let Some(handler) = globals.raw_get::<Option<Function>>(name)? {
                            handlers.raw_set(name, handler)?;
                            handlers.raw_set(hash, true)?;
                        }
                    }
                    handlers
                }))?,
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
