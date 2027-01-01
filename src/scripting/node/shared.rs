use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::{BufReader, PipeReader, Write},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    ptr,
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
    thread,
};

use anyhow::{Context, Result, ensure};
use serde_json::json;
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle},
    System::Threading::GetCurrentProcess,
};

use super::{
    HostOutput, Input, Process, RUNNER, functions, network, node_command, print_output,
    stop_with_server,
};
use crate::scripting::remote::channel::Ended;

const MEMORY_LIMIT: u32 = 512;
const FILE_THREADS: &str = "8";

thread_local! {
    static HOSTS: RefCell<BTreeMap<PathBuf, Weak<Host>>> = const { RefCell::new(BTreeMap::new()) };
}

struct Host {
    child: RefCell<Child>,
    input: RefCell<ChildStdin>,
    network: bool,
    next: Cell<u32>,
}

impl Host {
    fn launch(mut command: Command, network: bool) -> Result<Self> {
        let mut child = command
            .env("UV_THREADPOOL_SIZE", FILE_THREADS)
            .args([
                "--allow-worker",
                "--disallow-code-generation-from-strings",
                "--zero-fill-buffers",
                "--no-warnings",
            ])
            .arg(format!("--max-old-space-size={MEMORY_LIMIT}"))
            .args(["-e", &host_program()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not launch Node")?;
        stop_with_server(&child)?;
        let errors = child.stderr.take().context("missing Node errors")?;
        let input = child.stdin.take().context("missing Node input")?;
        let printed = HostOutput {
            channel: "script:node".into(),
            held: Mutex::new(None),
        };
        thread::Builder::new().spawn(move || print_output(BufReader::new(errors), &printed))?;
        let host = Self {
            child: RefCell::new(child),
            input: RefCell::new(input),
            network,
            next: Cell::new(1),
        };
        host.send(&json!({"program": RUNNER}))?;
        Ok(host)
    }

    fn send(&self, message: &serde_json::Value) -> Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.input
            .borrow_mut()
            .write_all(&line)
            .context("the shared Node process has stopped")
    }

    fn running(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(None))
    }

    fn give(&self, pipe: &impl AsRawHandle) -> Result<u64> {
        let mut handle = ptr::null_mut();
        let copied = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                pipe.as_raw_handle(),
                self.child.borrow().as_raw_handle(),
                &mut handle,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        ensure!(
            copied != 0,
            "could not connect to Node: {}",
            std::io::Error::last_os_error()
        );
        Ok(handle as u64)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let child = self.child.get_mut();
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn host_program() -> String {
    let thread =
        serde_json::to_string(include_str!("shared_thread.js")).expect("text is always valid JSON");
    format!(
        "const THREAD = {thread};\n{}",
        include_str!("shared_host.js")
    )
}

fn host(executable: &Path, server_root: &Path) -> Result<Option<Rc<Host>>> {
    let known = HOSTS.with_borrow(|hosts| hosts.get(executable).and_then(Weak::upgrade));
    if let Some(host) = known.filter(|host| host.running()) {
        return Ok(Some(host));
    }
    let mut command = node_command(executable)?;
    let support = network::allow(&mut command, server_root)?;
    if !functions::allow(
        &mut command,
        support.drops_permissions,
        super::Permissions::default(),
    ) {
        return Ok(None);
    }
    let host = Rc::new(Host::launch(command, support.network)?);
    HOSTS.with_borrow_mut(|hosts| hosts.insert(executable.to_owned(), Rc::downgrade(&host)));
    Ok(Some(host))
}

pub(super) struct Thread {
    host: Rc<Host>,
    id: u32,
    ended: Arc<Ended>,
}

impl Thread {
    pub(super) fn process(&self) -> u32 {
        self.host.child.borrow().id()
    }

    pub(super) fn ended(&self) -> &Arc<Ended> {
        &self.ended
    }

    pub(super) fn exited(&self) -> bool {
        self.ended.is_set()
    }

    pub(super) fn stop(&self) {
        let _ = self.host.send(&json!({"stop": self.id}));
    }
}

pub(super) fn start(
    executable: &Path,
    server_root: &Path,
    folder: &str,
    files: &[String],
    options: &[&str],
) -> Result<Option<(Process, Input, PipeReader)>> {
    let Some(host) = host(executable, server_root)? else {
        return Ok(None);
    };
    let (reader, input) = std::io::pipe()?;
    let (output, writer) = std::io::pipe()?;
    let id = host.next.replace(host.next.get() + 1);
    let mut flags = vec!["--permission"];
    flags.extend(files.iter().map(String::as_str));
    flags.extend([
        "--addons",
        "--allow-addons",
        "--experimental-vm-modules",
        "--no-warnings",
    ]);
    if host.network {
        flags.push("--allow-net");
    }
    host.send(&json!({
        "id": id,
        "input": [host.give(&reader)?, host.give(&reader)?],
        "output": host.give(&writer)?,
        "folder": folder,
        "options": options,
        "flags": flags,
        "memory": MEMORY_LIMIT,
    }))?;
    let thread = Thread {
        host,
        id,
        ended: Arc::new(Ended::new()?),
    };
    Ok(Some((Process::Shared(thread), Box::new(input), output)))
}
