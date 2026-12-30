use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsHandle, AsRawHandle, RawHandle},
    },
    path::Path,
    ptr,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    LoadLibraryExW, SetDefaultDllDirectories,
};
use zeroize::Zeroizing;

use super::{Artifact, EXECUTABLE_LIBRARY, FILE_SHARE_READ, initialize_graph, runtime_files};
use crate::{
    components::{
        catalog::{plan, require_manual_server},
        escrow::{Bridge as _, Runtime},
    },
    escrow::{read_packet, write_packet},
};

#[cfg(cfx_escrow_bridge)]
const BRIDGE: &[u8] = include_bytes!(env!("CFX_ESCROW_BRIDGE"));
#[cfg(not(cfx_escrow_bridge))]
const BRIDGE: &[u8] = &[];

const COMPONENTS: &[&str] = &[
    "net:base",
    "net:packet",
    "net:tcp-server",
    "net:http-server",
    "citizen:server:instance",
    "citizen:server:net",
    "citizen:server:state:fivesv",
    "citizen:resources:core",
    "citizen:resources:metadata:lua",
    "scripting:server",
    "citizen:scripting:core",
    "citizen:scripting:lua",
    "citizen:scripting:mono",
    "conhost:server",
    "vfs:core",
    "vfs:impl:server",
    "pool-sizes-state",
    "http-client",
    "svadhesive",
];

type Activate = unsafe extern "C" fn(*mut c_void) -> bool;
type Bootstrap =
    unsafe extern "C" fn(Activate, *mut c_void, *const u8, usize, *const u8, usize) -> bool;
type Reply = unsafe extern "C" fn(*mut c_void, *const u8, usize);
type Run = unsafe extern "C" fn(RawHandle, RawHandle) -> bool;
type Invoke = unsafe extern "C" fn(*const u8, usize, *mut u8, usize, Reply, *mut c_void) -> bool;

unsafe extern "C" {
    fn cfx_activate(component: *mut c_void) -> bool;
    fn _dup2(from: i32, to: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
    fn GetStdHandle(kind: u32) -> *mut c_void;
    fn SetStdHandle(kind: u32, handle: *mut c_void) -> i32;
}

pub(super) fn output_pipe() -> Result<File> {
    let output = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    unsafe {
        SetErrorMode(3);
        ensure!(_dup2(2, 1) == 0, "cannot isolate native output");
        ensure!(
            SetStdHandle(-11i32 as u32, GetStdHandle(-12i32 as u32)) != 0,
            "cannot redirect stdout"
        );
    }
    Ok(output)
}

unsafe extern "C" fn reply(state: *mut c_void, data: *const u8, len: usize) {
    if !data.is_null() && (1..=16 * 1024 * 1024).contains(&len) {
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        let output = unsafe { &mut *state.cast::<Vec<u8>>() };
        output.extend_from_slice(bytes);
    }
}

pub(super) fn load_bridge(artifact: &Artifact, directory: &Path) -> Result<(HMODULE, File)> {
    ensure!(!BRIDGE.is_empty(), "missing resource bridge");
    let flags = LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    ensure!(
        unsafe { SetDefaultDllDirectories(flags) } != 0,
        "cannot restrict DLL loading"
    );
    artifact.library("CoreRT", EXECUTABLE_LIBRARY)?;
    artifact.library("citizen:server:instance", EXECUTABLE_LIBRARY)?;
    let path = directory.join("resource-bridge.dll");
    File::create_new(&path)?.write_all(BRIDGE)?;
    let dll = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)?;
    ensure!(
        fs::read(&path)? == BRIDGE,
        "invalid embedded resource bridge"
    );
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let module = unsafe { LoadLibraryExW(path.as_ptr(), ptr::null_mut(), flags) };
    ensure!(!module.is_null(), "cannot load the resource bridge");
    Ok((module, dll))
}

struct Bridge {
    _artifact: Artifact,
    _dll: File,
    call: Invoke,
    run: Run,
}

unsafe impl Send for Bridge {}

impl Bridge {
    fn load(input: &mut impl Read, output: &mut File) -> Result<Self> {
        let binary = std::env::current_exe()?;
        let root = binary.parent().context("missing Cfx directory")?;
        let (mut artifact, component_time) = Artifact::verify_timed(root)?;
        let mut names = Vec::new();
        runtime_files(&artifact.root, &artifact.root.join("citizen"), &mut names)?;
        names.retain(|name| !name.starts_with("citizen/system_resources/"));
        names.sort_unstable();
        let started = std::time::Instant::now();
        let fingerprint = Artifact::fingerprint(&artifact.root, names, &mut artifact.files)?;
        let hash_time = component_time + started.elapsed();
        let expected = match artifact.build {
            38781 => "ba2cd070222a50f62594198e0871a45d67d59ece80034deb05cb9cfd69c79d30",
            38790 => "a2679702b82b300e018e2f6d700519f84f4cc694b70e06990137bb8143197bf6",
            _ => anyhow::bail!("unsupported resource host build"),
        };
        ensure!(
            fingerprint == expected,
            "citizen files differ from the original build {} artifact (expected {expected}, found {fingerprint}). Restore every citizen folder except system_resources",
            artifact.build
        );
        let components = artifact.catalog()?;
        require_manual_server(&components)?;
        plan(&components, "svadhesive")?;
        let (module, dll) = load_bridge(&artifact, &std::env::current_dir()?)?;
        let bootstrap = unsafe { GetProcAddress(module, c"cfx_escrow_initialize".as_ptr().cast()) }
            .context("missing Cfx initialization bridge")?;
        let call = unsafe { GetProcAddress(module, c"cfx_escrow_invoke".as_ptr().cast()) }
            .context("missing Cfx request bridge")?;
        let run = unsafe { GetProcAddress(module, c"cfx_escrow_run".as_ptr().cast()) }
            .context("missing Cfx script bridge")?;
        let services = initialize_graph(&artifact, &components, Some(COMPONENTS))?
            .context("missing resource services")?;
        write_packet(output, artifact.build.to_string().as_bytes())?;
        if crate::startup_profile::enabled() {
            write_packet(output, &(hash_time.as_micros() as u64).to_le_bytes())?;
        }
        let key = Zeroizing::new(read_packet(input, 256)?);
        let settings = read_packet(input, 4096)?;
        let bootstrap: Bootstrap = unsafe { std::mem::transmute(bootstrap) };
        let ok = unsafe {
            bootstrap(
                cfx_activate,
                services.as_ptr(),
                key.as_ptr(),
                key.len(),
                settings.as_ptr(),
                settings.len(),
            )
        };
        ensure!(ok, "Cfx initialization failed");
        let call: Invoke = unsafe { std::mem::transmute(call) };
        let run: Run = unsafe { std::mem::transmute(run) };
        let mut bridge = Self {
            _artifact: artifact,
            _dll: dll,
            call,
            run,
        };
        let data = bridge.invoke(&json!({"op": "info"}), &mut Vec::new())?;
        let info = serde_json::to_vec(&data)?;
        ensure!(
            !key.is_empty() && !info.windows(key.len()).any(|w| w == key.as_slice()),
            "invalid Cfx metadata"
        );
        write_packet(output, &info)?;
        Ok(bridge)
    }
}

impl crate::components::escrow::Bridge for Bridge {
    fn invoke(&mut self, request: &Value, bytes: &mut Vec<u8>) -> Result<Value> {
        let data = serde_json::to_vec(request)?;
        let mut out = Vec::<u8>::new();
        let ok = unsafe {
            (self.call)(
                data.as_ptr(),
                data.len(),
                bytes.as_mut_ptr(),
                bytes.len(),
                reply,
                ptr::from_mut(&mut out).cast(),
            )
        };
        ensure!(ok, "Cfx resource request failed");
        Ok(serde_json::from_slice(&out)?)
    }
}

pub(crate) fn worker(requests: &Path) -> Result<()> {
    let mut requests = File::options().read(true).write(true).open(requests)?;
    let mut output = output_pipe()?;
    let mut input = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let scratch = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(std::env::current_dir()?)?;
    std::env::set_current_dir(scratch.path())?;
    fs::create_dir("assets")?;
    let bridge = match Bridge::load(&mut input, &mut output) {
        Ok(bridge) => bridge,
        Err(error) => {
            let reason: String = format!("{error:#}").chars().take(1024).collect();
            write_packet(&mut output, &serde_json::to_vec(&json!({"error": reason}))?)?;
            return Err(error);
        }
    };
    let run = bridge.run;
    let mut runtime = Runtime::new(bridge);
    std::thread::Builder::new()
        .name("cfx-requests".into())
        .spawn(move || {
            let result = runtime.serve(&mut requests);
            std::process::exit(i32::from(result.is_err()));
        })?;
    ensure!(
        unsafe { run(input.as_raw_handle(), output.as_raw_handle()) },
        "the protected script host stopped"
    );
    Ok(())
}
