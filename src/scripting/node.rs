use std::{
    cell::{Cell, RefCell},
    ffi::c_int,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use super::{ScriptResources, StartupScripts, read_source, remote::channel::Channel, resolve_file};

use crate::server::ScriptWorld;
use mlua::{Function, Lua, Table, Value, ffi};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

mod functions;
mod network;
#[cfg(windows)]
mod shared;
#[cfg(not(windows))]
mod shared {
    use super::{Input, Process};

    pub(super) fn start(
        _executable: &std::path::Path,
        _server_root: &std::path::Path,
        _folder: &str,
        _files: &[String],
        _options: &[&str],
    ) -> anyhow::Result<Option<(Process, Input, std::io::Empty)>> {
        Ok(None)
    }
}

pub(super) struct Host {
    worker: Worker,
    scripts: Vec<Option<String>>,
}

struct HostOutput {
    channel: String,
    held: Mutex<Option<Vec<String>>>,
}

impl HostOutput {
    fn print(&self, text: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        match held.as_mut() {
            Some(lines) => lines.push(text.to_owned()),
            None => crate::console::line(&self.channel, format_args!("{text}"), false),
        }
    }

    fn release(&self) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        for text in held.take().into_iter().flatten() {
            crate::console::line(&self.channel, format_args!("{text}"), false);
        }
    }
}

pub(super) struct Boot {
    host: Host,
    input: Arc<Vec<u8>>,
    files: Vec<String>,
    sources: usize,
    started: Instant,
}

impl Boot {
    pub(super) fn finished(&mut self) -> bool {
        self.host.worker.pipe.booted.load(Ordering::Acquire)
            || self.host.exited()
            || self.started.elapsed() > BOOT_LIMIT
    }

    pub(super) fn adopt(self) -> Host {
        self.host.worker.printed.release();
        self.host
    }

    pub(super) fn discard(mut self) {
        self.host.worker.process.kill();
    }
}

type Input = Box<dyn Write + Send>;

enum Process {
    Own(Child),
    #[cfg(windows)]
    Shared(shared::Thread),
}

impl Process {
    fn id(&self) -> u32 {
        match self {
            Self::Own(child) => child.id(),
            #[cfg(windows)]
            Self::Shared(thread) => thread.process(),
        }
    }

    fn exited(&mut self) -> bool {
        match self {
            Self::Own(child) => !matches!(child.try_wait(), Ok(None)),
            #[cfg(windows)]
            Self::Shared(thread) => thread.exited(),
        }
    }

    fn kill(&mut self) {
        match self {
            Self::Own(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            #[cfg(windows)]
            Self::Shared(thread) => thread.stop(),
        }
    }
}

struct Worker {
    process: Process,
    printed: Arc<HostOutput>,
    pipe: Rc<Pipe>,
    callbacks: Option<(Function, Function)>,
}

struct Pipe {
    started: mpsc::Receiver<Input>,
    input: RefCell<Option<Input>>,
    channel: RefCell<Option<Channel>>,
    output: mpsc::Receiver<Vec<u8>>,
    booted: Arc<AtomicBool>,
    awake: Arc<AtomicBool>,
    poll: Cell<bool>,
    next_timer: Cell<Option<Instant>>,
    deadline_cache: std::cell::OnceCell<Rc<super::tick_queue::HostDeadline>>,
    failed: Cell<bool>,
    depth: Cell<usize>,
    modules: Option<ModuleTree>,
    resource: String,
}

thread_local! {
    static NATIVE_NAMES: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    pub(super) static BROKEN_SCRIPTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

const BOOT_LIMIT: Duration = Duration::from_secs(10);
const REPLY_MARKER: u8 = 1;
const WAKE: &[u8] = b"[\"wake\"]\n";
const CALLBACK_RELEASE_BATCH: usize = 128;
const CALLBACK_COLLECT_INTERVAL: u32 = 8192;
const SOURCE_FILE_LIMIT: u64 = 4 * 1024 * 1024;
const SOURCE_TOTAL_LIMIT: usize = 8 * 1024 * 1024;
const SOURCE_COUNT_LIMIT: usize = 256;
const PACKAGE_FILE_LIMIT: u64 = 32 * 1024 * 1024;
const PACKAGE_TOTAL_LIMIT: usize = 256 * 1024 * 1024;
const FILE_ARGUMENTS_LIMIT: usize = 24 * 1024;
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

pub(crate) use network::check_ahead;
#[cfg(fxserver_bundle)]
pub(crate) use network::trust_bundled;

pub(super) struct Runtime<'a> {
    pub(super) server_root: &'a Path,
    pub(super) default: &'a Path,
    pub(super) versions: &'a std::collections::BTreeMap<String, std::path::PathBuf>,
    pub(super) permissions: Permissions,
    pub(super) files: FileAccess,
    pub(super) wake: &'a Arc<Notify>,
    pub(super) ahead: bool,
    pub(super) alone: bool,
}

#[derive(Default)]
pub(super) struct FileAccess {
    pub(super) read: Vec<(PathBuf, String)>,
    pub(super) write: Vec<PathBuf>,
}

impl FileAccess {
    fn arguments(&self, own: &Path) -> Result<Vec<String>> {
        let read = "--allow-fs-read";
        let write = "--allow-fs-write";
        let mut arguments = vec![allow(read, own)?, allow(write, own)?];
        for folder in &self.write {
            arguments.push(allow(write, folder)?);
        }
        let roots = self.read.iter().map(|(root, _)| root.as_path());
        let folders = roots.clone().filter_map(Path::parent);
        let readable = |folders: &mut dyn Iterator<Item = &Path>| {
            let entries: Vec<_> = folders
                .map(|folder| allow(read, folder))
                .collect::<Result<_>>()?;
            let length = entries.iter().map(|entry| entry.len() + 3).sum::<usize>();
            anyhow::Ok((length <= FILE_ARGUMENTS_LIMIT).then_some(entries))
        };
        let entries = match readable(&mut roots.clone())? {
            Some(entries) => Some(entries),
            None => readable(
                &mut folders
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter(),
            )?,
        };
        arguments.extend(entries.context("too many resource folders for JavaScript file access")?);
        Ok(arguments)
    }
}

fn allow(option: &str, folder: &Path) -> Result<String> {
    let folder = folder.to_str().context("non-UTF-8 resource path")?;
    let folder = folder.strip_prefix(r"\\?\").unwrap_or(folder);
    ensure!(
        !folder.contains('*'),
        "a resource folder contains '*': {folder}"
    );
    Ok(format!("{option}={folder}"))
}

#[derive(Clone, Copy, Default, serde::Serialize)]
pub(super) struct Permissions {
    pub(super) worker: bool,
    pub(super) child_process: bool,
    #[serde(skip)]
    pub(super) csharp: bool,
}

pub(super) fn start(
    runtime: Option<Runtime<'_>>,
    digest: Option<&str>,
    name: &str,
    plan: &mut StartupScripts<'_>,
    resources: &ScriptResources,
    boot: Option<Boot>,
) -> Result<Option<Boot>> {
    let definition = plan.definition;
    let mut scripts = Vec::new();
    let mut bytes = 0;
    for declaration in definition.metadata.scripts() {
        let Ok(script) = std::str::from_utf8(declaration) else {
            continue;
        };
        if script.ends_with(".lua") || (!javascript(script) && !script.contains(['*', '?'])) {
            continue;
        }
        let Ok((root, paths)) = plan.paths(resources, script) else {
            continue;
        };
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
            scripts.push((filename.into_owned(), source));
        }
    }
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
    let script_count = scripts.len();
    let mut modules = std::collections::BTreeMap::new();
    let declarations = definition.metadata.entries(b"node_module");
    let discover = declarations.is_empty() && !scripts.is_empty() && digest.is_none();
    let module_tree = discover.then(|| ModuleTree {
        root: definition.root.clone(),
        lookups: Cell::new(0),
        files: Cell::new(script_count),
        bytes: Cell::new(bytes),
    });
    for declaration in declarations {
        let pattern = std::str::from_utf8(declaration).context("invalid Node module path")?;
        ensure!(
            digest.is_none(),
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
    let runtime = runtime.context("missing node_executable")?;
    let permissions = runtime.permissions;
    let answers = std::collections::BTreeMap::from([(
        serde_json::to_string(&("native", "GetResourcePath", name))?,
        serde_json::to_string(&definition.display_path)?,
    )]);
    let mut input = serde_json::to_vec(&(
        name,
        &scripts,
        modules,
        discover,
        &definition.root,
        permissions,
        &runtime.files.read,
        answers,
    ))?;
    input.pop();
    let sources = input.len();
    let root = definition.root.canonicalize()?;
    ensure!(root == definition.root, "Node resource root changed");
    let files = runtime.files.arguments(&root)?;
    if let Some(boot) = boot {
        if boot.input[..boot.sources] == input && boot.files == files {
            return Ok(Some(boot));
        }
        boot.discard();
    }
    if let Some(names) = NATIVE_NAMES.with_borrow(Option::clone) {
        input.push(b',');
        serde_json::to_writer(&mut input, &names)?;
    }
    input.extend(b"]\n");
    let input = Arc::new(input);
    let selected = definition
        .metadata
        .entries(b"node_version")
        .first()
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|version| runtime.versions.get_key_value(version));
    let executable = selected.map_or(runtime.default, |(_, path)| path.as_path());
    let mut options = vec![if runtime.ahead { "ahead" } else { "now" }];
    options.extend(selected.map(|(version, _)| version.as_str()));
    let path = root.to_str().context("non-UTF-8 Node resource path")?;
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let shared = if runtime.alone || permissions.worker || permissions.child_process {
        None
    } else {
        shared::start(executable, runtime.server_root, path, &files, &options)?
    };
    let worker = if let Some((process, stdin, stdout)) = shared {
        connect(
            process,
            stdin,
            stdout,
            name,
            Arc::clone(&input),
            module_tree,
            Arc::clone(runtime.wake),
        )?
    } else {
        let mut command = node_command(executable)?;
        command.current_dir(path);
        command.args(&files);
        #[cfg(target_os = "linux")]
        command.arg("--allow-fs-read=/proc/self/fd/0");
        let support = network::allow(&mut command, runtime.server_root)?;
        functions::allow(&mut command, support.drops_permissions, permissions);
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
            command.env(
                "NODE_OPTIONS",
                "--disable-warning=PERM0001 --disable-warning=PERM0002 --disable-warning=PERM0006 --disable-warning=ExperimentalWarning",
            );
        } else {
            command.arg("--disallow-code-generation-from-strings");
        }
        command.args([
            "--max-old-space-size=512",
            "--zero-fill-buffers",
            "--experimental-vm-modules",
            "--disable-warning=ExperimentalWarning",
        ]);
        launch(
            command,
            name,
            Arc::clone(&input),
            module_tree,
            &options,
            Arc::clone(runtime.wake),
        )?
    };
    Ok(Some(Boot {
        host: Host {
            worker,
            scripts: scripts.into_iter().map(|(name, _)| Some(name)).collect(),
        },
        input,
        files,
        sources,
        started: Instant::now(),
    }))
}

const RUNNER: &str = concat!(
    include_str!("node_builtins.js"),
    include_str!("node_commonjs.js"),
    include_str!("node_modules.js"),
    "function loadEventEmitter2() {",
    include_str!("node/eventemitter2.js"),
    "\n}\nfunction loadMsgpack() {",
    include_str!("node/msgpack.js"),
    "\n}\n",
    include_str!("node/codec.js"),
    include_str!("node.js")
);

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

#[cfg(windows)]
fn stop_with_server(child: &Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        );
        job as usize
    });
    let assigned = unsafe { AssignProcessToJobObject(job as _, child.as_raw_handle()) };
    ensure!(
        assigned != 0,
        "could not attach Node to the server: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

fn launch(
    mut command: Command,
    name: &str,
    input: Arc<Vec<u8>>,
    module_tree: Option<ModuleTree>,
    options: &[&str],
    wake: Arc<Notify>,
) -> Result<Worker> {
    command.args(["-e", include_str!("node_bootstrap.js")]);
    command.arg(RUNNER.len().to_string());
    command.args(options);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not launch Node")?;
    #[cfg(windows)]
    stop_with_server(&child)?;
    let stdin: Input = Box::new(child.stdin.take().context("missing Node input")?);
    let stdout = child.stdout.take().context("missing Node output")?;
    let stderr = child.stderr.take().context("missing Node errors")?;
    let worker = connect(
        Process::Own(child),
        stdin,
        stdout,
        name,
        input,
        module_tree,
        wake,
    )?;
    let errors = Arc::clone(&worker.printed);
    thread::Builder::new().spawn(move || print_output(BufReader::new(stderr), &errors))?;
    Ok(worker)
}

fn connect(
    process: Process,
    mut stdin: Input,
    stdout: impl Read + Send + 'static,
    name: &str,
    input: Arc<Vec<u8>>,
    module_tree: Option<ModuleTree>,
    wake: Arc<Notify>,
) -> Result<Worker> {
    let (started_tx, started) = mpsc::sync_channel(1);
    let (output_tx, output) = mpsc::sync_channel(1);
    let awake = Arc::new(AtomicBool::new(false));
    let booted = Arc::new(AtomicBool::new(false));
    let printed = Arc::new(HostOutput {
        channel: format!("script:{name}"),
        held: Mutex::new(Some(Vec::new())),
    });
    let own = matches!(process, Process::Own(_));
    #[cfg(windows)]
    let ended = match &process {
        Process::Own(_) => None,
        Process::Shared(thread) => Some(Arc::clone(thread.ended())),
    };
    let host = Worker {
        process,
        printed: Arc::clone(&printed),
        pipe: Rc::new(Pipe {
            started,
            input: RefCell::new(None),
            channel: RefCell::new(None),
            output,
            booted: Arc::clone(&booted),
            awake: Arc::clone(&awake),
            poll: Cell::new(false),
            next_timer: Cell::new(None),
            deadline_cache: Default::default(),
            failed: Cell::new(false),
            depth: Cell::new(0),
            modules: module_tree,
            resource: name.to_owned(),
        }),
        callbacks: None,
    };
    let mut stdout = BufReader::new(stdout);
    thread::Builder::new().spawn(move || {
        let runner = if own { RUNNER } else { "" };
        let sent = stdin
            .write_all(runner.as_bytes())
            .and_then(|()| stdin.write_all(&input));
        drop(input);
        if sent.is_ok() && started_tx.send(stdin).is_ok() {
            while let Some(line) = read_reply(&mut stdout, &printed) {
                let asked = line == WAKE;
                awake.store(asked, Ordering::Release);
                if asked {
                    wake.notify_one();
                    continue;
                }
                booted.store(true, Ordering::Release);
                if output_tx.send(line).is_err() {
                    break;
                }
            }
        }
        #[cfg(windows)]
        if let Some(ended) = ended {
            ended.set();
        }
    })?;
    Ok(host)
}

fn print_output(mut output: impl BufRead, host: &HostOutput) {
    let mut line = Vec::new();
    while output
        .by_ref()
        .take(64 * 1024)
        .read_until(b'\n', &mut line)
        .is_ok_and(|length| length > 0)
    {
        let printed = String::from_utf8_lossy(&line);
        host.print(printed.trim_end_matches(['\r', '\n']));
        line.clear();
    }
}

fn read_reply(output: &mut impl BufRead, host: &HostOutput) -> Option<Vec<u8>> {
    loop {
        let mut line = Vec::new();
        output
            .by_ref()
            .take(REPLY_LIMIT)
            .read_until(b'\n', &mut line)
            .ok()?;
        if line.is_empty() {
            return None;
        }
        let marker = line.iter().position(|byte| *byte == REPLY_MARKER);
        let printed = String::from_utf8_lossy(&line[..marker.unwrap_or(line.len())]);
        let printed = printed.trim_end_matches(['\r', '\n']);
        if !printed.is_empty() {
            host.print(printed);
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

const PACKED_LIMIT: usize = super::messagepack::MAX_BYTES;
const REPLY_LIMIT: u64 = 512 * 1024 * 1024;

fn packet_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        result.push(char::from(DIGITS[usize::from(byte >> 4)]));
        result.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    result
}

fn packet_bytes(hex: &str) -> Option<Vec<u8>> {
    let (pairs, []) = hex.as_bytes().as_chunks::<2>() else {
        return None;
    };
    if pairs.len() > PACKED_LIMIT {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    pairs
        .iter()
        .map(|&[high, low]| Some((digit(high)? << 4 | digit(low)?) as u8))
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
    *target = match target.as_str()? {
        "NaN" => Value::F64(f64::from_bits(0x7ff0_0000_0000_0001)),
        "Infinity" => Value::F64(f64::INFINITY),
        "-Infinity" => Value::F64(f64::NEG_INFINITY),
        hex => Value::Binary(packet_bytes(hex)?),
    };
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
        if paths.len() > 16_384 {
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
        crate::contained_file::changed();
        let depth = self.depth.get();
        ensure!(!self.failed.get(), "Node host unavailable");
        ensure!(depth < 16, "Node callback nesting limit exceeded");
        if depth > 0 {
            message.insert(0, b'@');
        }
        self.depth.set(depth + 1);
        let result = self.run(message, handler, depth > 0);
        self.depth.set(depth);
        if result.is_err() {
            self.failed.set(true);
        }
        result
    }

    fn send(&self, message: &[u8]) -> Result<()> {
        let mut input = self.input.borrow_mut();
        if input.is_none() {
            *input = Some(self.started.recv()?);
        }
        input
            .as_mut()
            .context("Node input closed")?
            .write_all(message)?;
        Ok(())
    }

    fn grant(&self, message: &mut Vec<u8>) -> Result<()> {
        if let Some(channel) = self.channel.borrow_mut().as_mut() {
            self.awake.store(false, Ordering::Release);
            let claimed = channel.claim();
            channel.spin(claimed);
            if claimed {
                return Ok(crate::escrow::write_packet(channel, message)?);
            }
        }
        message.push(b'\n');
        self.send(message)
    }

    fn answer(&self, message: &mut Vec<u8>) -> Result<()> {
        if let Some(channel) = self.channel.borrow_mut().as_mut() {
            channel.spin(true);
            return Ok(crate::escrow::write_packet(channel, message)?);
        }
        message.push(b'\n');
        self.send(message)
    }

    fn receive(&self) -> Result<Vec<u8>> {
        if let Some(channel) = self.channel.borrow_mut().as_mut() {
            return Ok(crate::escrow::read_packet(channel, REPLY_LIMIT as usize)?);
        }
        Ok(self.output.recv()?)
    }

    fn share_memory(&self, process: &Process) -> Result<()> {
        let opened = match process {
            Process::Own(child) => Channel::open(child.id()),
            #[cfg(windows)]
            Process::Shared(thread) => Channel::open_until(thread.process(), thread.ended()),
        };
        let Ok((channel, handles)) = opened else {
            return Ok(());
        };
        self.send(format!("{{\"channel\":{handles:?}}}\n").as_bytes())?;
        let reply = self
            .output
            .recv()
            .context("Node host exited before responding")?;
        self.awake.store(true, Ordering::Release);
        if reply.starts_with(b"[\"channel\",true") {
            *self.channel.borrow_mut() = Some(channel);
        }
        Ok(())
    }

    fn sleeping(&self, now: Instant) -> bool {
        !self.poll.get()
            && !self.awake.load(Ordering::Acquire)
            && self.next_timer.get().is_none_or(|due| due > now)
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

    fn run(&self, mut message: Vec<u8>, handler: &Function, mut asked: bool) -> Result<String> {
        loop {
            if !message.is_empty() {
                let sent = if asked {
                    self.answer(&mut message)
                } else {
                    self.grant(&mut message)
                };
                sent.context("sending Node input")?;
            }
            asked = true;
            let response = self
                .receive()
                .context("Node host exited before responding")?;
            let mut request = std::str::from_utf8(&response)?;
            let operation = request
                .strip_prefix("[\"")
                .and_then(|rest| rest.split('"').next())
                .context("invalid Node message")?;
            let logged: (&str, String, serde_json::Value);
            match operation {
                "module" => {
                    let tree = self
                        .modules
                        .as_ref()
                        .context("unexpected Node module request")?;
                    let source = serde_json::from_str::<(&str, String)>(request)
                        .map_err(Into::into)
                        .and_then(|(_, key)| tree.source(&key));
                    message = match source {
                        Ok(source) => serde_json::to_vec(&source)?,
                        Err(_) => b"!Node module unavailable or exceeds resource limits".to_vec(),
                    };
                    continue;
                }
                "ready" => {
                    let (_, reply, delay, messages): (
                        &str,
                        &serde_json::value::RawValue,
                        serde_json::Value,
                        serde_json::Value,
                    ) = serde_json::from_str(request)?;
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
                    self.print_messages(&messages);
                    return Ok(reply.get().to_owned());
                }
                "pack" | "unpack" => {
                    message = serde_json::from_str(request)
                        .ok()
                        .and_then(|request| messagepack(operation, &request))
                        .unwrap_or_else(|| "!Invalid or oversized MessagePack value".into())
                        .into_bytes();
                    continue;
                }
                "logged" => {
                    logged = serde_json::from_str(request)?;
                    self.print_messages(&logged.2);
                    request = &logged.1;
                }
                _ => {}
            }
            message = match handler.call::<String>(request) {
                Ok(reply) if !reply.is_empty() => {
                    if operation == "names" {
                        NATIVE_NAMES.set(Some(reply.clone()));
                    }
                    reply.into_bytes()
                }
                _ => b"!Resource callback failed".to_vec(),
            };
        }
    }
}

impl Host {
    pub(super) fn bind(&mut self, lua: &Lua, world: &ScriptWorld) -> Result<()> {
        let _entered = super::script_host::enter(lua);
        let natives: Table = lua.named_registry_value(super::natives::lazy::NAMED)?;
        self.worker.bind(lua, world, &natives)
    }

    pub(super) fn load(&mut self, script: &str) -> Result<bool> {
        let next = self
            .scripts
            .iter()
            .position(|name| name.as_deref() == Some(script));
        let Some(index) = next else {
            return Ok(false);
        };
        self.scripts[index] = None;
        let (handler, settle) = self
            .worker
            .callbacks
            .clone()
            .context("Node host not bound")?;
        let reply = self
            .worker
            .pipe
            .exchange(format!("{{\"load\":{index}}}").into_bytes(), &handler)?;
        if reply.starts_with('[') {
            settle.call::<()>(reply)?;
            return Ok(true);
        }
        let reply: serde_json::Value = serde_json::from_str(&reply)?;
        match reply["failed"].as_str() {
            Some(error) => {
                #[cfg(test)]
                BROKEN_SCRIPTS.with_borrow_mut(|broken| broken.push(script.to_owned()));
                anyhow::bail!("{error}")
            }
            None => Ok(true),
        }
    }

    pub(super) fn attach(&self, cache: &Rc<super::tick_queue::HostDeadline>) {
        self.worker
            .pipe
            .deadline_cache
            .get_or_init(|| Rc::clone(cache));
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.worker.pipe.next_timer.get()
    }

    pub(super) fn sleeping(&self, now: Instant) -> bool {
        self.worker.pipe.sleeping(now)
    }

    pub(super) fn tick(&self) -> Option<impl FnOnce() -> Result<()> + use<>> {
        self.worker.tick()
    }

    #[cfg(test)]
    pub(super) fn shares_memory(&self) -> bool {
        self.worker.pipe.channel.borrow().is_some()
    }

    pub(super) fn awake(&self) -> bool {
        self.worker.pipe.awake.load(Ordering::Acquire)
    }

    pub(super) fn process(&self) -> u32 {
        self.worker.process.id()
    }

    pub(super) fn shares_process(&self) -> bool {
        !matches!(self.worker.process, Process::Own(_))
    }

    pub(super) fn exited(&mut self) -> bool {
        self.worker.exited()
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

fn msgpack_text(bytes: &[u8]) -> String {
    let mut bytes = bytes.iter().map(|&byte| u32::from(byte));
    let mut text = String::new();
    while let Some(lead) = bytes.next() {
        let (mut code, following) = match lead {
            0xc0..=0xdf => (lead & 0x1f, 1),
            0xe0..=0xef => (lead & 0x0f, 2),
            0xf0..=0xf7 => (lead & 0x07, 3),
            _ => (lead, 0),
        };
        for _ in 0..following {
            code = code << 6 | bytes.next().unwrap_or(0) & 0x3f;
        }
        text.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    text
}

impl CallbackProjection<'_> {
    fn reference(&mut self, value: Value) -> mlua::Result<Option<Value>> {
        if self.references.raw_len() >= 512 {
            return Err(mlua::Error::runtime("Lua callback limit exceeded"));
        }
        let path = self.lua.create_sequence_from(self.path.iter())?;
        let pair = self.lua.create_sequence_from([Value::Table(path), value])?;
        self.references
            .raw_set(self.references.raw_len() + 1, pair)?;
        Ok(Some(Value::Function(self.null.clone())))
    }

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
            return self.reference(value.clone());
        }
        let table = match value {
            Value::Table(table) => table,
            Value::Number(number) if !number.is_finite() => {
                let name = if number.is_nan() {
                    "NaN"
                } else if *number > 0.0 {
                    "Infinity"
                } else {
                    "-Infinity"
                };
                return self.reference(Value::String(self.lua.create_string(name)?));
            }
            Value::String(text) if text.to_str().is_err() => {
                let text = msgpack_text(&text.as_bytes());
                return Ok(Some(Value::String(self.lua.create_string(text)?)));
            }
            _ => return Ok(None),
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

const PLAIN_DEPTH: usize = 60;
const PLAIN_VALUES: usize = 1 << 20;

unsafe fn plain_value(
    state: *mut ffi::lua_State,
    index: c_int,
    depth: usize,
    remaining: &mut usize,
) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    unsafe {
        match ffi::lua_type(state, index) {
            ffi::LUA_TFUNCTION => ffi::lua_rawequal(state, index, 2) != 0,
            ffi::LUA_TNUMBER => {
                ffi::lua_isinteger(state, index) != 0 || ffi::lua_tonumber(state, index).is_finite()
            }
            ffi::LUA_TSTRING => {
                let mut length = 0;
                let text = ffi::lua_tolstring(state, index, &mut length);
                std::str::from_utf8(std::slice::from_raw_parts(text.cast(), length)).is_ok()
            }
            ffi::LUA_TTABLE => {
                if depth == PLAIN_DEPTH
                    || ffi::lua_checkstack(state, 4) == 0
                    || ffi::lua_getmetatable(state, index) != 0
                {
                    return false;
                }
                ffi::lua_pushnil(state);
                while ffi::lua_next(state, index) != 0 {
                    let child = ffi::lua_gettop(state);
                    if !plain_value(state, child, depth + 1, remaining) {
                        return false;
                    }
                    ffi::lua_settop(state, child - 1);
                }
                true
            }
            _ => true,
        }
    }
}

unsafe extern "C-unwind" fn is_plain(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        ffi::lua_settop(state, 2);
        let plain = plain_value(state, 1, 0, &mut PLAIN_VALUES.clone());
        ffi::lua_settop(state, 0);
        ffi::lua_pushboolean(state, c_int::from(plain));
    }
    1
}

fn project_callbacks(lua: &Lua, (values, null): (Value, Function)) -> mlua::Result<(Value, Table)> {
    let mut projection = CallbackProjection {
        lua,
        null,
        references: lua.create_table()?,
        path: Vec::new(),
        remaining: PACKED_LIMIT,
    };
    let result = projection.project(&values)?.unwrap_or(values);
    Ok((result, projection.references))
}

impl Worker {
    fn bind(&mut self, lua: &Lua, world: &ScriptWorld, natives: &Table) -> Result<()> {
        let pipe = Rc::downgrade(&self.pipe);
        let dispatch = lua.create_function(move |_, (message, request): (String, Function)| {
            let pipe = pipe
                .upgrade()
                .ok_or_else(|| mlua::Error::runtime("Node host stopped"))?;
            pipe.exchange(message.into_bytes(), &request)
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
                if let Some(host) = super::script_host::current(lua) {
                    super::script_host::collect_references_to(&host.name)?;
                }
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
        let environment: Table = super::builtin::load!(
            lua,
            "Node environment",
            "local natives, globals = ...
            local lookup = {__index = function(_, name)
                local native = natives[name]
                if native ~= nil then return native end
                local known = rawget(globals, name)
                if known ~= nil then return known end
                local loaded = globals[name]
                globals[name] = nil
                return loaded
            end}
            return setmetatable({_G = setmetatable({}, lookup)}, lookup)"
        )?
        .call((natives, lua.globals()))?;
        self.callbacks = Some(
            lua.load(include_str!("node.lua"))
                .set_environment(environment)
                .set_name("=Node bridge")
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
                    unsafe { lua.create_c_function(is_plain) }?,
                    lua.create_function(project_callbacks)?,
                    lua.create_function(|lua, hex: mlua::LuaString| {
                        let bytes = hex.to_str().ok().and_then(|hex| packet_bytes(&hex));
                        let bytes =
                            bytes.ok_or_else(|| mlua::Error::runtime("Invalid byte sequence"))?;
                        lua.create_string(bytes)
                    })?,
                    lua.named_registry_value::<Function>("raw_node_payload")?,
                    lua.create_function(raw_event)?,
                    lua.named_registry_value::<Table>("raw_node_events")?,
                    lease,
                    take_released,
                ))?,
        );
        self.pipe.share_memory(&self.process)
    }

    fn tick(&self) -> Option<impl FnOnce() -> Result<()> + use<>> {
        if self.pipe.sleeping(Instant::now()) {
            return None;
        }
        let pipe = Rc::clone(&self.pipe);
        let (handler, settle) = self.callbacks.clone()?;
        Some(move || {
            let lua = handler.weak_lua().try_upgrade();
            let _entered = lua.as_ref().and_then(super::script_host::enter);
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
        self.pipe.failed.get() || self.process.exited()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pipe.failed.set(true);
        if let Some((_, settle)) = self.callbacks.take()
            && let Some(owner) = settle.weak_lua().try_upgrade()
        {
            let _entered = super::script_host::enter(&owner);
            if let Err(error) = settle.call::<()>(()) {
                crate::console::error!("Could not cancel pending Node exports: {error:#}");
            }
        }
        self.pipe.input.take();
        drop(self.pipe.started.try_recv());
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            if self.process.exited() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        #[cfg(windows)]
        if let (Process::Shared(_), Some(channel)) = (&self.process, &*self.pipe.channel.borrow()) {
            channel.close();
        }
        self.process.kill();
    }
}
