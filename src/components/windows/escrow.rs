use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsHandle},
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
use crate::escrow::{MAX_FILE, read_packet, write_packet};

mod assets;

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
}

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
        super::super::require_manual_server(&components)?;
        super::super::plan(&components, "svadhesive")?;
        let (module, dll) = load_bridge(&artifact, &std::env::current_dir()?)?;
        let bootstrap = unsafe { GetProcAddress(module, c"cfx_escrow_initialize".as_ptr().cast()) }
            .context("missing Cfx initialization bridge")?;
        let call = unsafe { GetProcAddress(module, c"cfx_escrow_invoke".as_ptr().cast()) }
            .context("missing Cfx request bridge")?;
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
        let bridge = Self {
            _artifact: artifact,
            _dll: dll,
            call,
        };
        let data = bridge.invoke(&json!({"op": "info"}), &mut [])?;
        let info = serde_json::to_vec(&data)?;
        ensure!(
            !key.is_empty() && !info.windows(key.len()).any(|w| w == key.as_slice()),
            "invalid Cfx metadata"
        );
        write_packet(output, &info)?;
        Ok(bridge)
    }

    fn invoke(&self, request: &Value, bytes: &mut [u8]) -> Result<Value> {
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

struct Runtime {
    bridge: Bridge,
    packages: BTreeMap<String, assets::Package>,
    grants: BTreeMap<String, BTreeSet<(String, String)>>,
    exports: bool,
}

impl Runtime {
    fn start_exports(&mut self) -> Result<()> {
        if self.exports {
            return Ok(());
        }
        let dir = Path::new("assets/rust_escrow_exports");
        fs::create_dir(dir)?;
        fs::write(
            dir.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_only 'yes'\nserver_script 'exports.lua'\n",
        )?;
        fs::write(dir.join("exports.lua"), include_bytes!("../exports.lua"))?;
        let request = json!({"op":"start","name":"rust_escrow_exports","folder":"rust_escrow_exports",
            "metadata":{"fx_version":["cerulean"],"game":["gta5"],"is_cfxv2":["true"],"server_only":["yes"],"server_script":["exports.lua"]}});
        ensure!(
            self.bridge.invoke(&request, &mut [])? == true,
            "cannot start Cfx export adapter"
        );
        self.exports = true;
        Ok(())
    }

    fn dispatch(&mut self, input: Value) -> Result<(Value, Vec<u8>)> {
        let name = input["name"].as_str().unwrap_or_default();
        let token = input["token"].as_str().unwrap_or_default();
        match input["op"].as_str() {
            Some("start") => {
                ensure!(name != "rust_escrow_exports", "reserved Cfx resource name");
                if input["lua"] == true {
                    self.start_exports()?;
                }
                let source = input["source"].as_str().context("missing directory")?;
                ensure!(!self.packages.contains_key(name), "resource already active");
                let Ok((package, metadata)) = assets::stage(
                    Path::new(source),
                    name,
                    Path::new("assets"),
                    input["protected"] == true,
                    input["lua"] == true,
                    &self.packages,
                ) else {
                    return Ok((json!({"error": "staging"}), Vec::new()));
                };
                let start = json!({"op": "start", "name": name, "metadata": metadata, "folder": package.folder()?});
                let ok = self.bridge.invoke(&start, &mut [])?;
                if ok == true {
                    self.packages.insert(name.into(), package);
                }
                Ok((ok, Vec::new()))
            }
            Some("tick") => Ok((self.bridge.invoke(&input, &mut [])?, Vec::new())),
            Some("export") => {
                ensure!(
                    self.exports && self.packages.contains_key(name),
                    "inactive Cfx export"
                );
                Ok((self.bridge.invoke(&input, &mut [])?, Vec::new()))
            }
            Some("stop") => {
                let ok = self.bridge.invoke(&input, &mut [])?;
                if ok == true {
                    self.packages.remove(name);
                    for files in self.grants.values_mut() {
                        files.retain(|(n, _)| n != name);
                    }
                }
                Ok((ok, Vec::new()))
            }
            Some("client") => {
                let result = self.bridge.invoke(&input, &mut [])?;
                if input["fields"]["method"] == "getConfiguration" && result.get("error").is_none()
                {
                    let entries = result["resources"]
                        .as_array()
                        .context("missing client configuration")?;
                    let requested: BTreeSet<_> = input["fields"]["resources"]
                        .as_str()
                        .context("missing requested resources")?
                        .split(';')
                        .collect();
                    let mut pending = BTreeSet::new();
                    let mut included = BTreeSet::new();
                    for entry in entries {
                        let name = entry["name"].as_str().context("missing resource name")?;
                        ensure!(
                            included.insert(name),
                            "duplicate resource in Cfx configuration"
                        );
                        let package = self
                            .packages
                            .get(name)
                            .context("unknown protected resource")?;
                        for group in ["files", "streamFiles"] {
                            let files =
                                entry[group].as_object().context("missing resource files")?;
                            for file in files.keys() {
                                ensure!(
                                    package.files.contains_key(file),
                                    "unexpected protected file"
                                );
                                pending.insert((name.into(), file.clone()));
                            }
                        }
                    }
                    ensure!(
                        !token.is_empty() && requested == included,
                        "incomplete Cfx configuration"
                    );
                    self.grants.entry(token.into()).or_default().extend(pending);
                }
                Ok((result, Vec::new()))
            }
            Some("download") => {
                let file = input["file"].as_str().context("missing file name")?;
                ensure!(
                    self.grants
                        .get(token)
                        .is_some_and(|files| files.contains(&(name.into(), file.into()))),
                    "no Cfx configuration for request"
                );
                let path = self
                    .packages
                    .get(name)
                    .and_then(|p| p.files.get(file))
                    .context("missing file")?;
                let mut bytes = assets::read(path, MAX_FILE)?;
                let request = json!({"op":"filter","name":name,"file":file,"token":token,"port":input["port"]});
                ensure!(
                    self.bridge.invoke(&request, &mut bytes)? == true,
                    "file rejected"
                );
                Ok((Value::Bool(true), bytes))
            }
            Some("release") => {
                self.grants.remove(token);
                Ok((self.bridge.invoke(&input, &mut [])?, Vec::new()))
            }
            _ => anyhow::bail!("unsupported Cfx resource operation"),
        }
    }
}

pub(crate) fn worker() -> Result<()> {
    let mut output = output_pipe()?;
    let mut input = io::stdin().lock();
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
    let mut runtime = Runtime {
        bridge,
        packages: BTreeMap::new(),
        grants: BTreeMap::new(),
        exports: false,
    };
    loop {
        let data = read_packet(&mut input, 8 * 1024 * 1024)?;
        let (header, bytes) = runtime
            .dispatch(serde_json::from_slice(&data)?)
            .unwrap_or_default();
        write_packet(&mut output, &serde_json::to_vec(&header)?)?;
        write_packet(&mut output, &bytes)?;
    }
}
