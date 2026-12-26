use std::{
    cell::{Cell, RefCell},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use super::{ScriptResources, StartupScripts, read_source, resolve_file};

use crate::{
    config::{SharedStartupState, StartupState},
    server::ScriptWorld,
};
use mlua::{Function, Lua, Table, Value};
use sha2::{Digest, Sha256};

mod network;

pub(super) struct Host {
    workers: Vec<Worker>,
    menu: Option<Worker>,
    pub(super) after_lua: bool,
}

struct Worker {
    child: Child,
    pipe: Rc<Pipe>,
    initial: Option<Vec<u8>>,
    callbacks: Option<(Function, Function)>,
}

struct Pipe {
    input: mpsc::SyncSender<Vec<u8>>,
    output: mpsc::Receiver<Vec<u8>>,
    poll: Cell<bool>,
    next_timer: Cell<Option<Instant>>,
    deadline_cache: std::cell::OnceCell<Rc<super::tick_queue::HostDeadline>>,
    failed: Cell<bool>,
    started: Cell<bool>,
    depth: Cell<usize>,
    deadline: Cell<Instant>,
    requests: Cell<usize>,
    modules: Option<ModuleTree>,
    resource: String,
}

const REPLY_MARKER: u8 = 1;
const CALLBACK_RELEASE_BATCH: usize = 128;
const CALLBACK_COLLECT_INTERVAL: u32 = 8192;
const SOURCE_FILE_LIMIT: u64 = 4 * 1024 * 1024;
const SOURCE_TOTAL_LIMIT: usize = 8 * 1024 * 1024;
const SOURCE_COUNT_LIMIT: usize = 256;
const PACKAGE_FILE_LIMIT: u64 = 32 * 1024 * 1024;
const PACKAGE_TOTAL_LIMIT: usize = 256 * 1024 * 1024;
const PACKAGE_COUNT_LIMIT: usize = 16_384;
const PACKAGE_LOOKUP_LIMIT: usize = 262_144;

fn module_file(name: &str) -> bool {
    [".js", ".cjs", ".mjs", ".json"]
        .iter()
        .any(|extension| name.ends_with(extension))
}

struct ModuleTree {
    root: PathBuf,
    lookups: Cell<usize>,
    files: Cell<usize>,
    bytes: Cell<usize>,
}

impl ModuleTree {
    fn directory(&self, name: &str) -> Result<Vec<(String, bool)>> {
        ensure!(
            name.len() <= 2048
                && !name.contains(['*', '?', '\\', ':', '\0'])
                && (name.is_empty()
                    || name.split('/').all(|part| !matches!(part, "" | "." | ".."))),
            "invalid directory"
        );
        let path = self.root.join(name).canonicalize()?;
        ensure!(path.starts_with(&self.root), "directory outside resource");
        let mut entries = Vec::new();
        let mut bytes = 0;
        for entry in path.read_dir()? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if !kind.is_file() && !kind.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            bytes += name.len();
            ensure!(
                entries.len() < 2048 && bytes <= 32768,
                "directory too large"
            );
            entries.push((name, kind.is_file()));
        }
        entries.sort_unstable();
        Ok(entries)
    }

    fn source(&self, name: &str) -> Result<Option<String>> {
        ensure!(
            name.len() <= 2048
                && !name.contains(['*', '?', '\\', ':', '\0'])
                && name.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "invalid Node module path"
        );
        ensure!(
            self.lookups.get() < PACKAGE_LOOKUP_LIMIT,
            "Node module lookup limit exceeded"
        );
        self.lookups.set(self.lookups.get() + 1);
        let path = match self.root.join(name).canonicalize() {
            Ok(path) => path,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        ensure!(path.starts_with(&self.root), "Node module outside resource");
        if path.is_dir() {
            return Ok(None);
        }
        ensure!(
            self.files.get() < PACKAGE_COUNT_LIMIT,
            "Node module count limit exceeded"
        );
        let remain = PACKAGE_TOTAL_LIMIT - self.bytes.get();
        let data = read_source(&path, "Node module", PACKAGE_FILE_LIMIT.min(remain as u64))?;
        let source = String::from_utf8(data).context("Node module must be UTF-8")?;
        self.files.set(self.files.get() + 1);
        self.bytes.set(self.bytes.get() + source.len());
        Ok(Some(source))
    }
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
    if script.ends_with(".js") {
        ensure!(
            enabled,
            "{kind} {name} requires the JavaScript server runtime ({script})"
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
    pub(super) server_root: &'a Path,
    pub(super) database_url: Option<&'a str>,
    pub(super) default: &'a Path,
    pub(super) versions: &'a std::collections::BTreeMap<String, std::path::PathBuf>,
    pub(super) permissions: Permissions,
}

#[derive(Clone, Copy, Default, serde::Serialize)]
pub(super) struct Permissions {
    pub(super) worker: bool,
    pub(super) child_process: bool,
}

fn oxmysql_bundle(source: &str) -> bool {
    [
        "mysql_connection_string",
        "require_promise",
        "createPool",
        "awaitConnection",
        "startTransaction",
        "isReady",
    ]
    .iter()
    .all(|symbol| source.contains(symbol))
}

pub(super) fn start(
    runtime: Option<Runtime<'_>>,
    digest: Option<&str>,
    local_oxmysql: bool,
    state: &SharedStartupState,
    name: &str,
    plan: &mut StartupScripts<'_>,
    resources: &ScriptResources,
) -> Result<Option<Host>> {
    let definition = plan.definition;
    let standalone = local_oxmysql && name == "oxmysql";
    let core = local_oxmysql && name == "ox_core";
    let mut driver = None;
    let mut owned_scripts = Vec::new();
    let mut scripts = Vec::new();
    let mut bytes = 0;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        if script.ends_with(".lua") || (!javascript(script) && !script.contains(['*', '?'])) {
            continue;
        }
        let (root, paths) = plan.paths(resources, script)?;
        ensure!(
            !script.ends_with(".js") || !paths.is_empty(),
            "no scripts matched {script}"
        );
        for relative in paths.iter() {
            let filename = relative.to_string_lossy();
            if script.contains(['*', '?']) {
                check_runtime(runtime.is_some(), name, definition.system, &filename)?;
            }
            if !filename.ends_with(".js") {
                continue;
            }
            let file = resolve_file(&root, &root.join(relative))?;
            let source = read_source(&file, "JavaScript", SOURCE_FILE_LIMIT)?;
            bytes += source.len();
            ensure!(
                bytes <= SOURCE_TOTAL_LIMIT && scripts.len() < SOURCE_COUNT_LIMIT,
                "JavaScript resource source limit exceeded"
            );
            let source = String::from_utf8(source).context("JavaScript must be UTF-8")?;
            let database = local_oxmysql && !core && oxmysql_bundle(&source);
            ensure!(
                !database || root == definition.root,
                "OxMySQL must load its database script from its own resource"
            );
            if standalone && root == definition.root {
                owned_scripts.push(scripts.len());
            }
            if database {
                ensure!(driver.is_none(), "multiple OxMySQL bundles in {name}");
                driver = Some(scripts.len());
            }
            scripts.push((filename.into_owned(), source));
        }
    }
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
    if let Some(expected) = digest {
        ensure!(
            scripts.len() == 1,
            "Node module profile requires one script in {name}"
        );
        ensure!(
            script_digest(scripts[0].1.as_bytes()).eq_ignore_ascii_case(expected),
            "Node script SHA-256 mismatch in {name}"
        );
    }
    if standalone && driver.is_none() {
        ensure!(
            !owned_scripts.is_empty(),
            "OxMySQL must load its database script from its own resource"
        );
        ensure!(
            owned_scripts.len() == 1,
            "Expected one OxMySQL bundle in {name}"
        );
        driver = Some(owned_scripts[0]);
    }
    let database = driver.map(|index| scripts.remove(index));
    if database.is_none()
        && name == "vMenu.Enhanced"
        && let [(path, source)] = scripts.as_slice()
        && path.replace('\\', "/") == "server/net_bridge.js"
        && script_digest(source.as_bytes())
            == "6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840"
        && definition
            .metadata
            .scripts()
            .any(|entry| entry == b"server/vMenu.Legacy.Core.Server.net.dll")
    {
        let runtime = runtime.context("missing node_executable")?;
        ensure!(
            definition.metadata.entries(b"mono_rt2").is_empty(),
            "vMenu requires a classic managed host"
        );
        ensure!(
            digest.is_some(),
            "pin vMenu.Enhanced server/net_bridge.js in node_module_sha256 before enabling network access"
        );
        let mut command = node_command(runtime.default)?;
        network::allow(&mut command, runtime.server_root)?;
        command.arg("--disable-warning=ExperimentalWarning");
        let mut worker = launch(
            command,
            name,
            serde_json::to_vec(source)?,
            None,
            None,
            include_str!("vmenu_bridge.js"),
        )?;
        let initial = worker.initial.take().context("missing vMenu bridge")?;
        worker.pipe.input.send(initial)?;
        let ready = worker.pipe.output.recv_timeout(Duration::from_secs(5))?;
        ensure!(ready == b"ready\n", "vMenu bridge did not initialize");
        worker.pipe.set_timer(Some(Instant::now()));
        return Ok(Some(Host {
            workers: Vec::new(),
            menu: Some(worker),
            after_lua: false,
        }));
    }
    let script_count = scripts.len() + usize::from(database.is_some());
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
    ensure!(
        !phone || declarations.is_empty(),
        "sd-phone cannot load extra modules in the cryptography profile"
    );
    let discover =
        !library && !phone && declarations.is_empty() && !scripts.is_empty() && digest.is_none();
    let module_tree = discover.then(|| ModuleTree {
        root: definition.root.clone(),
        lookups: Cell::new(0),
        files: Cell::new(script_count),
        bytes: Cell::new(bytes),
    });
    for declaration in declarations {
        let pattern = std::str::from_utf8(declaration).context("invalid Node module path")?;
        ensure!(
            (database.is_none() || !scripts.is_empty()) && digest.is_none(),
            "pinned Node resources cannot load additional modules"
        );
        let root = &definition.root;
        let paths = super::manifest::file_paths(root, pattern)?;
        ensure!(!paths.is_empty(), "no modules matched {pattern}");
        for relative in paths {
            let key = relative
                .to_str()
                .context("invalid module filename")?
                .replace('\\', "/");
            ensure!(module_file(&key), "unsupported Node module {key}");
            if modules.contains_key(&key) {
                continue;
            }
            let file = resolve_file(root, &root.join(&relative))?;
            let source = read_source(&file, "Node module", SOURCE_FILE_LIMIT)?;
            bytes += source.len();
            ensure!(
                bytes <= SOURCE_TOTAL_LIMIT && script_count + modules.len() < SOURCE_COUNT_LIMIT,
                "JavaScript resource source limit exceeded"
            );
            modules.insert(
                key,
                String::from_utf8(source).context("Node module must be UTF-8")?,
            );
        }
    }
    if script_count == 0 {
        return Ok(None);
    }
    let connection = if database.is_some() || core {
        ensure!(
            StartupState::read(state).can_read_convar(Some(name), b"mysql_connection_string"),
            "{name} cannot read mysql_connection_string under the configured convar permissions"
        );
        Some(
            std::env::var("FXSERVER_OXMYSQL_URL")
                .ok()
                .or_else(|| runtime.as_ref()?.database_url.map(str::to_owned))
                .context(
                    "local_oxmysql requires FXSERVER_OXMYSQL_URL or mysql_connection_string",
                )?,
        )
    } else {
        None
    };
    let runtime = runtime.context("missing node_executable")?;
    let mut host = Host {
        workers: Vec::new(),
        menu: None,
        after_lua: core || library,
    };
    if let Some((filename, source)) = database {
        let mut command = node_command(runtime.default)?;
        network::allow(&mut command, runtime.server_root)?;
        command.arg("--disable-warning=ExperimentalWarning");
        let input = serde_json::to_vec(&(&connection, name, filename))?;
        host.workers.push(launch(
            command,
            name,
            input,
            None,
            Some(StartupArgument::Database(source)),
            concat!(
                include_str!("local_database.js"),
                include_str!("oxmysql.js")
            ),
        )?);
        if scripts.is_empty() {
            return Ok(Some(host));
        }
    }
    let permissions = runtime.permissions;
    let input = if core {
        serde_json::to_vec(&(name, scripts, modules, connection))?
    } else {
        let bundled_pool = local_oxmysql
            && scripts.iter().any(|(_, source)| {
                source.contains("mysql2/promise.js")
                    && source.contains("require_promise")
                    && source.contains("mysql_connection_string")
            })
            && StartupState::read(state)
                .script_convar(name, b"mysql_connection_string")
                .is_some();
        serde_json::to_vec(&(
            name,
            scripts,
            modules,
            (),
            discover,
            bundled_pool,
            &definition.root,
            permissions,
        ))?
    };
    let selected = definition
        .metadata
        .entries(b"node_version")
        .first()
        .filter(|_| !core)
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|version| runtime.versions.get_key_value(version));
    let executable = selected.map_or(runtime.default, |(_, path)| path.as_path());
    let mut command = node_command(executable)?;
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
        concat!(
            include_str!("oxlib.js"),
            include_str!("node_stream.js"),
            include_str!("node.js")
        )
    } else if core {
        network::allow(&mut command, runtime.server_root)?;
        concat!(
            include_str!("local_database.js"),
            include_str!("oxcore.js"),
            include_str!("node_stream.js"),
            include_str!("node.js")
        )
    } else if phone {
        concat!(
            include_str!("sdphone.js"),
            include_str!("node_commonjs.js"),
            include_str!("node_modules.js"),
            include_str!("node_stream.js"),
            include_str!("node.js")
        )
    } else {
        let root = definition.root.canonicalize()?;
        ensure!(root == definition.root, "Node resource root changed");
        let path = root.to_str().context("non-UTF-8 Node resource path")?;
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        ensure!(!path.contains('*'), "invalid Node permission path");
        command.arg(format!("--allow-fs-read={path}"));
        command.arg(format!("--allow-fs-write={path}"));
        network::allow(&mut command, runtime.server_root)?;
        if permissions.worker {
            command.arg("--allow-worker");
        }
        if permissions.child_process {
            command.args(["--addons", "--allow-addons", "--allow-child-process"]);
            #[cfg(windows)]
            {
                let system = PathBuf::from(
                    std::env::var_os("SystemRoot").context("missing Windows system root")?,
                )
                .join("System32");
                command.env("ComSpec", system.join("cmd.exe"));
                command.env("PATH", system);
            }
        }
        if permissions.worker || permissions.child_process {
            command.current_dir(path).env(
                "NODE_OPTIONS",
                "--disable-warning=PERM0001 --disable-warning=PERM0002 --disable-warning=PERM0006 --disable-warning=ExperimentalWarning",
            );
        } else {
            command.arg("--disallow-code-generation-from-strings");
        }
        command.args([
            "--max-old-space-size=512",
            "--expose-gc",
            "--zero-fill-buffers",
            "--experimental-vm-modules",
            "--disable-warning=ExperimentalWarning",
        ]);
        concat!(
            include_str!("node_builtins.js"),
            include_str!("node_commonjs.js"),
            include_str!("node_modules.js"),
            include_str!("node.js")
        )
    };
    host.workers.push(launch(
        command,
        name,
        input,
        module_tree,
        selected.map(|(version, _)| StartupArgument::Version(version)),
        runner,
    )?);
    Ok(Some(host))
}

fn node_command(executable: &Path) -> Result<Command> {
    ensure!(executable.is_absolute(), "node_executable must be absolute");
    let mut command = Command::new(executable);
    command.env_clear();
    #[cfg(windows)]
    command.env(
        "SystemRoot",
        std::env::var_os("SystemRoot").context("missing Windows system root")?,
    );
    command.args(["--permission", "--max-old-space-size=64", "--no-addons"]);
    Ok(command)
}

enum StartupArgument<'a> {
    Version(&'a str),
    Database(String),
}

fn launch(
    mut command: Command,
    name: &str,
    input: Vec<u8>,
    module_tree: Option<ModuleTree>,
    argument: Option<StartupArgument<'_>>,
    runner: &'static str,
) -> Result<Worker> {
    command.args(["-e", include_str!("node_bootstrap.js")]);
    command.arg(runner.len().to_string());
    let source = match argument {
        Some(StartupArgument::Database(source)) => {
            command.arg(source.len().to_string());
            Some(source)
        }
        Some(StartupArgument::Version(version)) => {
            command.arg(version);
            None
        }
        None => None,
    };
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not launch Node")?;
    let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let (output_tx, output_rx) = mpsc::sync_channel(1);
    let mut host = Worker {
        child,
        pipe: Rc::new(Pipe {
            input: input_tx,
            output: output_rx,
            poll: Cell::new(false),
            next_timer: Cell::new(None),
            deadline_cache: Default::default(),
            failed: Cell::new(false),
            started: Cell::new(false),
            depth: Cell::new(0),
            deadline: Cell::new(Instant::now()),
            requests: Cell::new(0),
            modules: module_tree,
            resource: name.to_owned(),
        }),
        initial: Some(input),
        callbacks: None,
    };
    let mut stdin = host.child.stdin.take().context("missing Node input")?;
    let mut stdout = BufReader::new(host.child.stdout.take().context("missing Node output")?);
    let channel = format!("script:{name}");
    let stderr = host.child.stderr.take().context("missing Node errors")?;
    let error_channel = channel.clone();
    thread::Builder::new().spawn(move || print_output(BufReader::new(stderr), &error_channel))?;
    thread::Builder::new().spawn(move || {
        if stdin.write_all(runner.as_bytes()).is_err() {
            return;
        }
        if let Some(source) = source
            && stdin.write_all(source.as_bytes()).is_err()
        {
            return;
        }
        while let Ok(message) = input_rx.recv() {
            if message.is_empty()
                || stdin
                    .write_all(&message)
                    .and_then(|_| stdin.write_all(b"\n"))
                    .is_err()
            {
                break;
            }
            let Some(line) = read_reply(&mut stdout, &channel) else {
                break;
            };
            if output_tx.send(line).is_err() {
                break;
            }
        }
    })?;
    Ok(host)
}

fn print_output(mut output: impl BufRead, channel: &str) {
    let mut line = Vec::new();
    while output
        .by_ref()
        .take(64 * 1024)
        .read_until(b'\n', &mut line)
        .is_ok_and(|length| length > 0)
    {
        let printed = String::from_utf8_lossy(&line);
        crate::console::line(
            channel,
            format_args!("{}", printed.trim_end_matches(['\r', '\n'])),
            false,
        );
        line.clear();
    }
}

fn read_reply(output: &mut impl BufRead, channel: &str) -> Option<Vec<u8>> {
    loop {
        let mut line = Vec::new();
        output
            .by_ref()
            .take(1024 * 1024)
            .read_until(b'\n', &mut line)
            .ok()?;
        if line.is_empty() {
            return None;
        }
        let marker = line.iter().position(|byte| *byte == REPLY_MARKER);
        let printed = String::from_utf8_lossy(&line[..marker.unwrap_or(line.len())]);
        let printed = printed.trim_end_matches(['\r', '\n']);
        if !printed.is_empty() {
            crate::console::line(channel, format_args!("{printed}"), false);
        }
        if let Some(marker) = marker {
            return line.ends_with(b"\n").then(|| line.split_off(marker + 1));
        }
    }
}

fn packed_value(bytes: &[u8]) -> Option<String> {
    let value = rmp_serde::from_slice::<serde_json::Value>(bytes).ok()?;
    Some(value.to_string())
}

const PACKED_LIMIT: usize = 32_000;

fn packet_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn packet_bytes(hex: &str) -> Option<Vec<u8>> {
    if hex.len() > PACKED_LIMIT * 2 || !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

fn restore_binary(value: &mut rmpv::Value, path: &[serde_json::Value]) -> Option<()> {
    use rmpv::Value;
    let mut target = value;
    for key in path {
        target = match target {
            Value::Array(values) => {
                values.get_mut(usize::try_from(key.as_u64()?).ok()?.checked_sub(1)?)?
            }
            Value::Map(entries) => {
                let name = key.as_str()?;
                &mut entries
                    .iter_mut()
                    .find(|(k, _)| k.as_str() == Some(name))?
                    .1
            }
            _ => return None,
        };
    }
    *target = Value::Binary(packet_bytes(target.as_str()?)?);
    Some(())
}

fn collect_binary(
    value: &mut rmpv::Value,
    path: &mut Vec<serde_json::Value>,
    paths: &mut Vec<Vec<serde_json::Value>>,
) -> Option<()> {
    use rmpv::Value;
    match value {
        Value::Binary(bytes) => {
            if paths.len() >= 512 {
                return None;
            }
            paths.push(path.clone());
            *value = Value::from(packet_hex(bytes));
        }
        Value::Array(values) => {
            for (i, item) in values.iter_mut().enumerate() {
                path.push((i + 1).into());
                collect_binary(item, path, paths)?;
                path.pop();
            }
        }
        Value::Map(entries) => {
            for (key, item) in entries {
                path.push(key.as_str()?.into());
                collect_binary(item, path, paths)?;
                path.pop();
            }
        }
        Value::Ext(_, _) => return None,
        _ => {}
    }
    Some(())
}

fn raw_event(
    _: &Lua,
    (name, source, payload): (String, Value, mlua::LuaString),
) -> mlua::Result<(Option<String>, Option<String>)> {
    let source = match source {
        Value::Integer(id) => serde_json::Value::from(id),
        _ => serde_json::Value::from(""),
    };
    let bytes = payload.as_bytes();
    let wire = packet_hex(&bytes);
    let mut paths = Vec::new();
    if let Ok(mut values) = rmpv::decode::read_value_with_max_depth(&mut bytes.as_ref(), 128)
        && values.is_array()
        && collect_binary(&mut values, &mut Vec::new(), &mut paths).is_some()
    {
        let event = serde_json::json!({"event": name, "wire": wire, "binary": paths});
        if let Ok(message) = serde_json::to_string(&(event, source, values)) {
            return Ok((Some(message), None));
        }
    }
    Ok((None, Some(wire)))
}

fn messagepack(operation: &str, request: &serde_json::Value) -> Option<String> {
    let value = &request[1];
    if operation == "pack" {
        let paths = request[2].as_array()?;
        if paths.len() > 512 {
            return None;
        }
        let bytes = if paths.is_empty() {
            rmp_serde::to_vec(value).ok()?
        } else {
            let mut value = rmpv::ext::to_value(value).ok()?;
            for path in paths {
                restore_binary(&mut value, path.as_array()?)?;
            }
            let mut bytes = Vec::new();
            rmpv::encode::write_value(&mut bytes, &value).ok()?;
            bytes
        };
        if bytes.len() > PACKED_LIMIT {
            return None;
        }
        Some(format!("\"{}\"", packet_hex(&bytes)))
    } else {
        let bytes = packet_bytes(value.as_str()?)?;
        if !bytes.iter().any(|byte| matches!(byte, 0xc4..=0xc6)) {
            return Some(format!("[{},[]]", packed_value(&bytes)?));
        }
        let mut value = rmpv::decode::read_value_with_max_depth(&mut bytes.as_slice(), 128).ok()?;
        let mut paths = Vec::new();
        collect_binary(&mut value, &mut Vec::new(), &mut paths)?;
        serde_json::to_string(&(value, paths)).ok()
    }
}

impl Pipe {
    fn set_timer(&self, next: Option<Instant>) {
        if self.next_timer.replace(next) != next
            && let Some(cache) = self.deadline_cache.get()
        {
            cache.invalidate();
        }
    }

    fn exchange(&self, mut message: Vec<u8>, handler: &Function) -> Result<String> {
        let depth = self.depth.get();
        ensure!(!self.failed.get(), "Node host unavailable");
        ensure!(depth < 16, "Node callback nesting limit exceeded");
        if depth == 0 {
            self.requests.set(0);
            self.deadline
                .set(Instant::now() + Duration::from_secs(if self.started.get() { 1 } else { 30 }));
        } else {
            message.insert(0, b'@');
        }
        self.depth.set(depth + 1);
        let result = self.run(message, handler);
        self.depth.set(depth);
        if result.is_err() {
            self.failed.set(true);
        }
        result
    }

    fn print_messages(&self, entries: &serde_json::Value) {
        if let Some(messages) = entries.as_array() {
            let channel = format!("script:{}", self.resource);
            for entry in messages {
                if let Some(message) = entry[1].as_str() {
                    let message = if crate::console::styled() {
                        message
                            .strip_prefix(&format!("[{}] ", self.resource))
                            .unwrap_or(message)
                    } else {
                        message
                    };
                    match entry[0].as_str() {
                        Some("info") => {
                            crate::console::line(&channel, format_args!("{message}"), false)
                        }
                        Some("warn") => {
                            crate::console::line(&channel, format_args!("[WARN] {message}"), true)
                        }
                        Some("error") => {
                            crate::console::line(&channel, format_args!("[ERROR] {message}"), true)
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn run(&self, mut message: Vec<u8>, handler: &Function) -> Result<String> {
        while self.requests.get() < 256 {
            self.input.try_send(message).context("sending Node input")?;
            let response = self
                .output
                .recv_timeout(
                    self.deadline
                        .get()
                        .saturating_duration_since(Instant::now()),
                )
                .map_err(|error| match error {
                    mpsc::RecvTimeoutError::Disconnected => {
                        anyhow::anyhow!("Node host exited before responding")
                    }
                    mpsc::RecvTimeoutError::Timeout => {
                        anyhow::anyhow!("Node host response timed out")
                    }
                })?;
            let json: serde_json::Value = serde_json::from_slice(&response)?;
            if json[0] == "failed" {
                let file = json[1].as_str().unwrap_or("JavaScript");
                let reason = json[2].as_str().unwrap_or("Node script failed");
                anyhow::bail!("@{}/{file}: {reason}", self.resource);
            }
            if json[0] == "readdir" {
                self.requests.set(self.requests.get() + 1);
                message = match self
                    .modules
                    .as_ref()
                    .zip(json[1].as_str())
                    .and_then(|(tree, path)| tree.directory(path).ok())
                {
                    Some(entries) => serde_json::to_vec(&entries)?,
                    None => b"!Directory unavailable".to_vec(),
                };
                continue;
            }
            if json[0] == "module" {
                self.deadline.set(
                    self.deadline
                        .get()
                        .max(Instant::now() + Duration::from_secs(5)),
                );
                let tree = self
                    .modules
                    .as_ref()
                    .context("unexpected Node module request")?;
                message =
                    match tree.source(json[1].as_str().context("invalid Node module request")?) {
                        Ok(source) => serde_json::to_vec(&source)?,
                        Err(_) => b"!Node module unavailable or exceeds resource limits".to_vec(),
                    };
                continue;
            }
            self.requests.set(self.requests.get() + 1);
            if json[0] == "ready" {
                self.started.set(true);
                let delay = &json[2];
                self.poll.set(delay.as_bool().unwrap_or(false));
                let next = if delay.is_boolean() {
                    None
                } else {
                    let ms = delay.as_u64().context("invalid Node timer state")?;
                    Some(
                        Instant::now()
                            .checked_add(Duration::from_millis(ms))
                            .context("invalid Node timer deadline")?,
                    )
                };
                self.set_timer(next);
                self.print_messages(&json[3]);
                return Ok(json[1].to_string());
            }
            if let Some(operation @ ("pack" | "unpack")) = json[0].as_str() {
                message = messagepack(operation, &json)
                    .unwrap_or_else(|| "!Invalid or oversized MessagePack value".into())
                    .into_bytes();
                continue;
            }
            let request = if json[0] == "logged" {
                self.print_messages(&json[2]);
                json[1].as_str().context("missing Node request")?
            } else {
                std::str::from_utf8(&response)?
            };
            message = match handler.call::<String>(request) {
                Ok(reply) if !reply.is_empty() => reply.into_bytes(),
                _ => b"!Resource callback failed".to_vec(),
            };
        }
        anyhow::bail!("Node callback request limit exceeded")
    }
}

fn is_menu_request(frame: &str) -> bool {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let Some((_, data)) = frame.split_once(':') else {
        return false;
    };
    let Ok(bytes) = STANDARD.decode(data) else {
        return false;
    };
    let Some(end) = bytes.iter().take(5).position(|byte| byte & 128 == 0) else {
        return false;
    };
    bytes[end + 1..].starts_with(b"vMenu.Enhanced:NetBridge:")
}

impl Host {
    pub(super) fn bind(&mut self, lua: &Lua, world: &ScriptWorld) -> Result<()> {
        for worker in &mut self.workers {
            worker.bind(lua, world)?;
        }
        Ok(())
    }

    fn all_workers(&self) -> impl Iterator<Item = &Worker> {
        self.workers.iter().chain(self.menu.iter())
    }

    pub(super) fn attach(&self, cache: &Rc<super::tick_queue::HostDeadline>) {
        for worker in self.all_workers() {
            worker.pipe.deadline_cache.get_or_init(|| Rc::clone(cache));
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.all_workers()
            .filter_map(|worker| worker.pipe.next_timer.get())
            .min()
    }

    pub(super) fn sleeping(&self, now: Instant) -> bool {
        self.all_workers().all(|worker| {
            !worker.pipe.poll.get() && worker.pipe.next_timer.get().is_none_or(|due| due > now)
        })
    }

    pub(super) fn tick(&self) -> Option<impl FnOnce() -> Result<()> + use<>> {
        let ticks: Vec<_> = self.workers.iter().filter_map(Worker::tick).collect();
        (!ticks.is_empty()).then_some(move || ticks.into_iter().try_for_each(|tick| tick()))
    }

    pub(super) fn exited(&mut self) -> bool {
        self.workers
            .iter_mut()
            .chain(self.menu.iter_mut())
            .any(Worker::exited)
    }

    pub(super) fn menu_events(&self, events: &mut Option<String>) -> Result<Option<String>> {
        let Some(worker) = &self.menu else {
            return Ok(None);
        };
        let pipe = &worker.pipe;
        let batch = events.take();
        if let Some(batch) = batch.as_deref() {
            let public = batch
                .split(',')
                .filter(|frame| !is_menu_request(frame))
                .collect::<Vec<_>>()
                .join(",");
            *events = (!public.is_empty()).then_some(public);
        }
        if batch.is_none()
            && pipe
                .next_timer
                .get()
                .is_some_and(|due| due > Instant::now())
        {
            return Ok(None);
        }
        pipe.input
            .try_send(batch.map_or_else(|| vec![b'-'], String::into_bytes))?;
        let reply = pipe.output.recv_timeout(Duration::from_secs(1))?;
        let frames = std::str::from_utf8(&reply)?.trim_end();
        pipe.set_timer(Some(Instant::now() + Duration::from_millis(50)));
        Ok((!frames.is_empty()).then(|| frames.to_owned()))
    }
}

struct CallbackLease {
    id: i64,
    released: Rc<RefCell<Vec<i64>>>,
}

impl CallbackLease {
    fn id(&self) -> i64 {
        self.id
    }
}

impl Drop for CallbackLease {
    fn drop(&mut self) {
        self.released.borrow_mut().push(self.id);
    }
}

struct CallbackProjection<'a> {
    lua: &'a Lua,
    null: Function,
    references: Table,
    path: Vec<Value>,
    remaining: usize,
}

impl CallbackProjection<'_> {
    fn project(&mut self, value: &Value) -> mlua::Result<Option<Value>> {
        if self.path.len() > 64 || self.remaining == 0 {
            return Err(mlua::Error::runtime("Node value traversal limit exceeded"));
        }
        self.remaining -= 1;
        let callable = match value {
            Value::Function(function) => function != &self.null,
            Value::Table(table) => match table.metatable() {
                Some(meta) => {
                    table.raw_get::<bool>("__cfx_functionReference")?
                        && matches!(meta.raw_get::<Value>("__call")?, Value::Function(_))
                }
                None => false,
            },
            _ => false,
        };
        if callable {
            if self.references.raw_len() >= 512 {
                return Err(mlua::Error::runtime("Lua callback limit exceeded"));
            }
            let path = self.lua.create_sequence_from(self.path.iter())?;
            let pair = self
                .lua
                .create_sequence_from([Value::Table(path), value.clone()])?;
            self.references
                .raw_set(self.references.raw_len() + 1, pair)?;
            return Ok(Some(Value::Function(self.null.clone())));
        }
        let Value::Table(table) = value else {
            return Ok(None);
        };
        let mut copy = None;
        for pair in table.clone().pairs::<Value, Value>() {
            let (key, child) = pair?;
            self.path.push(key.clone());
            let replacement = self.project(&child)?;
            self.path.pop();
            if let Some(replacement) = replacement {
                if copy.is_none() {
                    let output = self.lua.create_table()?;
                    table.for_each::<Value, Value>(|k, v| output.raw_set(k, v))?;
                    copy = Some(output);
                }
                if let Some(output) = &copy {
                    output.raw_set(key, replacement)?;
                }
            }
        }
        Ok(copy.map(Value::Table))
    }
}

fn project_callbacks(lua: &Lua, (values, null): (Value, Function)) -> mlua::Result<(Value, Table)> {
    let mut projection = CallbackProjection {
        lua,
        null,
        references: lua.create_table()?,
        path: Vec::new(),
        remaining: 512 * 1024,
    };
    let result = projection.project(&values)?.unwrap_or(values);
    Ok((result, projection.references))
}

impl Worker {
    fn bind(&mut self, lua: &Lua, world: &ScriptWorld) -> Result<()> {
        let pipe = Rc::downgrade(&self.pipe);
        let initial = Cell::new(self.initial.take());
        let dispatch = lua.create_function(move |_, (message, request): (String, Function)| {
            let pipe = pipe
                .upgrade()
                .ok_or_else(|| mlua::Error::runtime("Node host stopped"))?;
            let message = initial.take().unwrap_or_else(|| message.into_bytes());
            pipe.exchange(message, &request)
                .map_err(mlua::Error::external)
        })?;
        let world = world.clone();
        let read_bag = lua.create_function(move |_, (bag, key): (String, String)| {
            let bag = bag.split('\0').next().unwrap_or_default();
            let key = key.split('\0').next().unwrap_or_default();
            Ok(world
                .state_bag_value(bag.as_bytes(), key.as_bytes())
                .as_deref()
                .and_then(packed_value))
        })?;
        let released = Rc::new(RefCell::new(Vec::new()));
        let pending = Rc::clone(&released);
        let received = Cell::new(0_u32);
        let lease = lua.create_function(move |lua, id: i64| {
            received.set(received.get().wrapping_add(1));
            if received.get().is_multiple_of(CALLBACK_COLLECT_INTERVAL) {
                lua.gc_collect()?;
            }
            let lease = CallbackLease {
                id,
                released: Rc::clone(&pending),
            };
            lua.create_function(move |_, ()| Ok(lease.id()))
        })?;
        let take_released = lua.create_function(move |_, ()| {
            let mut released = released.borrow_mut();
            Ok((released.len() >= CALLBACK_RELEASE_BATCH).then(|| std::mem::take(&mut *released)))
        })?;
        self.callbacks = Some(
            lua.load(include_str!("node.lua"))
                .set_name("Node bridge")
                .call((
                    dispatch,
                    read_bag,
                    lua.create_sequence_from(
                        super::natives::node_bindings().map(|(_, name, _)| name),
                    )?,
                    lua.create_function(|_, data: mlua::LuaString| {
                        use base64::{Engine as _, engine::general_purpose::STANDARD};
                        Ok(STANDARD.encode(data.as_bytes()))
                    })?,
                    lua.create_function(project_callbacks)?,
                    lua.named_registry_value::<Function>("add_node_event_handler")?,
                    lua.create_function(raw_event)?,
                    lua.named_registry_value::<Table>("raw_node_events")?,
                    lease,
                    take_released,
                ))?,
        );
        Ok(())
    }

    fn tick(&self) -> Option<impl FnOnce() -> Result<()> + use<>> {
        if !self.pipe.poll.get()
            && self
                .pipe
                .next_timer
                .get()
                .is_none_or(|due| due > Instant::now())
        {
            return None;
        }
        let pipe = Rc::clone(&self.pipe);
        let (handler, settle) = self.callbacks.clone()?;
        Some(move || {
            let completed = pipe.exchange(b"null".to_vec(), &handler)?;
            if completed != "[]"
                && let Err(error) = settle.call::<()>(completed)
            {
                pipe.failed.set(true);
                return Err(error.into());
            }
            Ok(())
        })
    }

    fn exited(&mut self) -> bool {
        self.pipe.failed.get() || !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pipe.failed.set(true);
        if let Some((_, settle)) = self.callbacks.take()
            && let Some(_owner) = settle.weak_lua().try_upgrade()
            && let Err(error) = settle.call::<()>(())
        {
            crate::console::error!("Could not cancel pending Node exports: {error:#}");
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

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn menu_worker_refreshes_the_shared_deadline_after_polling() -> Result<()> {
    let source = "on('vMenu.Enhanced:NetBridge:Hello', () => {}); emit('vMenu.Enhanced:NetBridge:Hello', 'probe');";
    let mut worker = launch(
        node_command(Path::new(&std::env::var("NODE_EXECUTABLE")?))?,
        "vMenu.Enhanced",
        serde_json::to_vec(source)?,
        None,
        None,
        include_str!("vmenu_bridge.js"),
    )?;
    worker.pipe.input.send(worker.initial.take().unwrap())?;
    assert_eq!(
        worker.pipe.output.recv_timeout(Duration::from_secs(5))?,
        b"ready\n"
    );
    let due = Instant::now();
    worker.pipe.set_timer(Some(due));
    let host = Host {
        workers: Vec::new(),
        menu: Some(worker),
        after_lua: false,
    };
    let cache = Rc::new(super::tick_queue::HostDeadline::default());
    host.attach(&cache);
    assert_eq!(cache.get_or_compute(|| host.deadline()), Some(due));
    assert!(!host.sleeping(due));
    assert!(host.menu_events(&mut None)?.is_some());
    let next = cache.get_or_compute(|| host.deadline()).unwrap();
    assert!(next > due);
    assert!(host.sleeping(due));
    assert!(!host.sleeping(next));
    Ok(())
}
