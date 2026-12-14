use std::{
    collections::BTreeSet,
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            FindResourceW, GetProcAddress, LOAD_LIBRARY_AS_DATAFILE,
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, LoadResource, LockResource,
            SetDefaultDllDirectories, SizeofResource,
        },
    },
    core::w,
};

use super::{Component, plan};

mod escrow;
mod monitor;
pub(crate) use escrow::worker;
pub(crate) use monitor::monitor;

const FILE_SHARE_READ: u32 = 1;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const EXECUTABLE_LIBRARY: u32 = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;

pub(crate) struct ProcessComponents {
    _creation: Option<ServerCreateSubscription>,
    _instances: Vec<NonNull<c_void>>,
    _artifact: Artifact,
}

static NATIVE_CREATIONS: AtomicUsize = AtomicUsize::new(0);

struct ServerCreateSubscription {
    module: HMODULE,
    cookie: usize,
}

extern "C" fn native_server_created() {
    NATIVE_CREATIONS.fetch_add(1, Ordering::Relaxed);
    let _ = writeln!(
        io::stderr(),
        "Received native OnServerCreate in the Rust host."
    );
}

impl ServerCreateSubscription {
    fn connect(artifact: &Artifact) -> Result<Self> {
        let module = artifact.library("citizen:server:instance", EXECUTABLE_LIBRARY)?;
        let cookie = unsafe { cfx_connect_server_create(module, native_server_created) };
        if cookie == usize::MAX {
            unsafe { FreeLibrary(module) };
            bail!("cannot subscribe to citizen-server-instance OnServerCreate");
        }
        eprintln!("Subscribed to native OnServerCreate (registration {cookie}).");
        Ok(Self { module, cookie })
    }
}

impl Drop for ServerCreateSubscription {
    fn drop(&mut self) {
        unsafe {
            cfx_disconnect_server_create(self.module, self.cookie);
            FreeLibrary(self.module);
        }
        let _ = writeln!(
            io::stderr(),
            "Disconnected from native OnServerCreate ({} notifications).",
            NATIVE_CREATIONS.swap(0, Ordering::Relaxed)
        );
    }
}

struct Artifact {
    root: PathBuf,
    build: u32,
    files: Vec<File>,
}

#[test]
fn component_hashes_preserve_input_order_and_hold_read_locks() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mut names = Vec::new();
    let mut expected = Sha256::new();
    for (i, length) in [0, 900_000, 17, 1, 65_536, 65_537, 9]
        .into_iter()
        .enumerate()
    {
        let name = format!("{}.dll", 9 - i);
        let bytes = vec![i as u8; length];
        fs::write(root.join(&name), &bytes)?;
        expected.update(name.as_bytes());
        expected.update([0]);
        expected.update(Sha256::digest(&bytes));
        names.push(name);
    }
    let mut locks = Vec::new();
    let actual = Artifact::fingerprint(root, names.clone(), &mut locks)?;
    assert_eq!(
        actual,
        expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert_eq!(locks.len(), names.len());
    for name in &names {
        assert!(File::options().write(true).open(root.join(name)).is_err());
    }
    drop(locks);
    fs::remove_file(root.join(names.last().unwrap()))?;
    let mut locks = Vec::new();
    assert!(Artifact::fingerprint(root, names, &mut locks).is_err());
    assert!(locks.is_empty());
    Ok(())
}

fn runtime_files(root: &Path, directory: &Path, names: &mut Vec<String>) -> Result<()> {
    let metadata = directory.symlink_metadata()?;
    ensure!(
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "linked runtime path"
    );
    if metadata.is_file() {
        let name = directory
            .strip_prefix(root)?
            .to_str()
            .context("non-Unicode runtime path")?;
        names.push(name.replace('\\', "/").to_ascii_lowercase());
        ensure!(names.len() <= 411, "unexpected runtime files");
    } else {
        ensure!(
            metadata.is_dir() && directory.strip_prefix(root)?.components().count() < 16,
            "invalid runtime directory"
        );
        for entry in fs::read_dir(directory)? {
            runtime_files(root, &entry?.path(), names)?;
        }
    }
    Ok(())
}

impl Artifact {
    fn verify(directory: &Path) -> Result<Self> {
        Ok(Self::verify_timed(directory)?.0)
    }

    fn verify_timed(directory: &Path) -> Result<(Self, Duration)> {
        let root = directory
            .canonicalize()
            .context("cannot resolve component directory")?;
        let mut names = Vec::new();
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let file = entry.file_name();
            let name = file
                .to_str()
                .context("non-Unicode artifact filename")?
                .to_ascii_lowercase();
            if name == "components.json" || name.ends_with(".dll") {
                ensure!(
                    entry.file_type()?.is_file(),
                    "invalid component file {name}"
                );
                names.push(name);
            }
        }
        names.sort_unstable();
        ensure!(
            names.len() == 100 && names.windows(2).all(|pair| pair[0] != pair[1]),
            "expected the original components.json and 99 DLLs from Windows 38781 or 38790"
        );
        let mut files = Vec::new();
        let started = Instant::now();
        let fingerprint = Self::fingerprint(&root, names, &mut files)?;
        let elapsed = started.elapsed();
        let build = match fingerprint.as_str() {
            "c666d3528bcc1f049668193d97332bc853671c92b1abd5e6e49392601b9df5c1" => 38781,
            "5ee9648956501050a0e5e1c8a8b692291234f6a1be6396d46c2221f787211093" => 38790,
            _ => bail!("unrecognized Windows component set, no DLLs loaded"),
        };
        Ok((Self { root, build, files }, elapsed))
    }

    fn verify_mono(&mut self) -> Result<()> {
        let mut names = Vec::new();
        let citizen = self.root.join("citizen");
        ensure!(
            citizen.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "linked citizen directory"
        );
        runtime_files(&self.root, &citizen.join("clr2"), &mut names)?;
        names.sort_unstable();
        let expected = match self.build {
            38781 => "9fdde517aeea6bbb923ebcf8038dc3edf636e0cfd6cd513fb62d2453b052daa3",
            38790 => "1b2568014e13406f2f6171f362298feff221c179d23f5836e00e72b28e2628a3",
            _ => bail!("unsupported Mono build"),
        };
        ensure!(
            Self::fingerprint(&self.root, names, &mut self.files)? == expected,
            "mismatched Mono files for Windows {}",
            self.build
        );
        Ok(())
    }

    fn fingerprint(root: &Path, names: Vec<String>, files: &mut Vec<File>) -> Result<String> {
        let mut locked = Vec::with_capacity(names.len());
        for name in names {
            let file = File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(root.join(&name))
                .with_context(|| format!("cannot lock {name}"))?;
            locked.push((name, file, [0u8; 32]));
        }
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        let batch = locked.len().div_ceil(workers).max(1);
        std::thread::scope(|scope| -> Result<()> {
            let mut jobs = Vec::new();
            for group in locked.chunks_mut(batch) {
                jobs.push(scope.spawn(move || -> Result<()> {
                    let mut buffer = [0; 65536];
                    for (name, file, result) in group {
                        let mut digest = Sha256::new();
                        loop {
                            let count = file
                                .read(&mut buffer)
                                .with_context(|| format!("cannot hash {name}"))?;
                            if count == 0 {
                                break;
                            }
                            digest.update(&buffer[..count]);
                        }
                        *result = digest.finalize().into();
                    }
                    Ok(())
                }));
            }
            for job in jobs {
                job.join()
                    .map_err(|_| anyhow::anyhow!("component verification worker stopped"))??;
            }
            Ok(())
        })?;
        let mut hash = Sha256::new();
        for (name, file, digest) in locked {
            hash.update(name.as_bytes());
            hash.update([0]);
            hash.update(digest);
            files.push(file);
        }
        Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    fn library(&self, name: &str, flags: u32) -> Result<HMODULE> {
        let filename = format!("{}.dll", name.replace(':', "-"));
        let path: Vec<_> = self
            .root
            .join(filename)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let module = unsafe { LoadLibraryExW(path.as_ptr(), ptr::null_mut(), flags) };
        if module.is_null() {
            return Err(io::Error::last_os_error()).with_context(|| format!("loading {name}"));
        }
        Ok(module)
    }

    fn manifest(&self, name: &str) -> Result<Component> {
        let module = self.library(name, LOAD_LIBRARY_AS_DATAFILE)?;
        let result = read_manifest(module, name);
        unsafe {
            FreeLibrary(module);
        }
        result
    }

    fn catalog(&self) -> Result<Vec<Component>> {
        let names: Vec<String> =
            serde_json::from_slice(&fs::read(self.root.join("components.json"))?)?;
        names.iter().map(|name| self.manifest(name)).collect()
    }

    fn create(&self, name: &str) -> Result<NonNull<c_void>> {
        let module = self.library(name, EXECUTABLE_LIBRARY)?;
        let factory = unsafe { GetProcAddress(module, c"CreateComponent".as_ptr().cast()) }
            .with_context(|| format!("{name} has no CreateComponent export"))?;
        let create: unsafe extern "C" fn() -> *mut c_void = unsafe { std::mem::transmute(factory) };
        NonNull::new(unsafe { create() }).with_context(|| format!("{name} factory returned null"))
    }
}

fn read_manifest(module: HMODULE, name: &str) -> Result<Component> {
    let resource =
        unsafe { FindResourceW(module, w!("FXCOMPONENT"), ptr::without_provenance(115)) };
    ensure!(!resource.is_null(), "missing FXCOMPONENT in {name}");
    let size = unsafe { SizeofResource(module, resource) };
    ensure!(
        (1..=65536).contains(&size),
        "invalid manifest size for {name}"
    );
    let handle = unsafe { LoadResource(module, resource) };
    ensure!(!handle.is_null(), "cannot load manifest for {name}");
    let data = unsafe { LockResource(handle) };
    ensure!(!data.is_null(), "cannot lock manifest for {name}");
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size as usize) };
    Component::from_manifest(name, bytes).with_context(|| format!("reading manifest for {name}"))
}

struct Initialization<'a> {
    pending: BTreeSet<&'a str>,
    current: String,
    resource_host: bool,
    deferred: Option<NonNull<c_void>>,
}

#[repr(u8)]
enum Action {
    Reject,
    Initialize,
    Skip,
}

unsafe extern "C" {
    fn cfx_connect_server_create(module: HMODULE, observer: extern "C" fn()) -> usize;
    fn cfx_disconnect_server_create(module: HMODULE, cookie: usize);
    fn cfx_initialize(
        core: HMODULE,
        state: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut c_void) -> Action,
        inspect: *const std::ffi::c_char,
        instance_count: *mut usize,
    ) -> bool;
}

unsafe extern "C" fn accept_component(
    state: *mut c_void,
    name: *const u8,
    len: usize,
    instance: *mut c_void,
) -> Action {
    let state = unsafe { &mut *state.cast::<Initialization<'_>>() };
    if name.is_null() || !(1..=256).contains(&len) {
        return Action::Reject;
    }
    let Ok(name) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(name, len) }) else {
        return Action::Reject;
    };
    name.clone_into(&mut state.current);
    if !state.pending.remove(name) || instance.is_null() {
        return Action::Reject;
    }
    if !state.resource_host {
        return Action::Initialize;
    }
    match name {
        "citizen:server:impl" => {
            state.deferred = NonNull::new(instance);
            Action::Skip
        }
        "net:base"
        | "net:packet"
        | "net:tcp-server"
        | "net:http-server"
        | "citizen:server:instance"
        | "citizen:server:net"
        | "citizen:server:state:fivesv"
        | "citizen:resources:core"
        | "citizen:resources:metadata:lua"
        | "scripting:server"
        | "citizen:scripting:core"
        | "citizen:scripting:lua"
        | "citizen:scripting:mono"
        | "conhost:server"
        | "vfs:core"
        | "vfs:impl:server"
        | "pool-sizes-state"
        | "http-client"
        | "svadhesive" => Action::Initialize,
        _ => Action::Skip,
    }
}

fn initialize_graph(
    artifact: &Artifact,
    components: &[Component],
    resource_host: bool,
) -> Result<Option<NonNull<c_void>>> {
    ensure!(
        !cfg!(target_feature = "crt-static"),
        "CoreRT requires the shared MSVC runtime"
    );
    ensure!(
        std::env::current_exe()?.as_os_str().encode_wide().count() < 512,
        "executable path exceeds the CoreRT path limit"
    );
    let mut state = Initialization {
        pending: components
            .iter()
            .filter(|c| c.manifest.automatic)
            .map(|c| c.manifest.name.as_str())
            .collect(),
        current: "CoreRT".into(),
        resource_host,
        deferred: None,
    };
    let count = state.pending.len();
    ensure!(
        state.pending.contains("svadhesive"),
        "missing automatic svadhesive"
    );
    let flags = LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    if unsafe { SetDefaultDllDirectories(flags) } == 0 {
        return Err(io::Error::last_os_error()).context("restricting CoreRT DLL search paths");
    }
    let core = artifact.library("CoreRT", EXECUTABLE_LIBRARY)?;
    let context = ptr::from_mut(&mut state).cast();
    let mut native_servers = usize::MAX;
    ensure!(
        unsafe {
            cfx_initialize(
                core,
                context,
                accept_component,
                c"citizen:server:main".as_ptr(),
                &mut native_servers,
            )
        },
        "native initialization failed at {}",
        state.current
    );
    ensure!(
        native_servers == 0,
        "unexpected native citizen:server:main instance"
    );
    ensure!(
        state.pending.is_empty(),
        "missing initializers: {:?}",
        state.pending
    );
    if resource_host {
        ensure!(
            state.deferred.is_some(),
            "missing deferred resource services"
        );
        return Ok(state.deferred);
    }
    eprintln!(
        "Initialized {count} native components including svadhesive through CoreRT. Native citizen:server:main instances: {native_servers}. Licensing, anti-cheat and Asset Escrow remain inactive."
    );
    Ok(None)
}

pub(crate) fn load(directory: &Path, initialize: bool) -> Result<ProcessComponents> {
    let mut artifact = Artifact::verify(directory)?;
    if initialize {
        artifact
            .verify_mono()
            .context("expected original citizen/clr2 beside the Rust executable")?;
    }
    let components = artifact.catalog()?;
    super::require_manual_server(&components)?;
    let order = plan(&components, "svadhesive")?;
    ensure!(
        order.last() == Some(&"svadhesive"),
        "svadhesive must be automatic"
    );
    eprintln!(
        "Windows {}: verified {} component manifests",
        artifact.build,
        components.len()
    );
    if initialize {
        initialize_graph(&artifact, &components, false)?;
        return Ok(ProcessComponents {
            _creation: Some(ServerCreateSubscription::connect(&artifact)?),
            _instances: Vec::new(),
            _artifact: artifact,
        });
    }
    artifact.library("CoreRT", EXECUTABLE_LIBRARY)?;
    let instances = order
        .iter()
        .map(|name| artifact.create(name))
        .collect::<Result<Vec<_>>>()?;
    eprintln!(
        "Created {} native components including svadhesive. Initialization is unavailable. Licensing, anti-cheat and Asset Escrow remain inactive.",
        order.len()
    );
    Ok(ProcessComponents {
        _creation: None,
        _instances: instances,
        _artifact: artifact,
    })
}

#[test]
#[ignore = "requires an original Windows CFX_COMPONENT_DIR"]
fn svadhesive_requires_server_impl_without_server_main() -> Result<()> {
    let directory = std::env::var_os("CFX_COMPONENT_DIR").context("missing CFX_COMPONENT_DIR")?;
    let artifact = Artifact::verify(Path::new(&directory))?;
    let mut catalog = artifact.catalog()?;
    super::require_manual_server(&catalog)?;
    let order = plan(&catalog, "svadhesive")?;
    assert!(!order.contains(&"citizen:server:main"));
    assert!(order.contains(&"citizen:server:impl"));
    assert_eq!(order.last(), Some(&"svadhesive"));
    let adhesive = catalog
        .iter()
        .find(|item| item.manifest.name == "svadhesive")
        .context("missing svadhesive")?;
    assert!(
        adhesive
            .manifest
            .dependencies
            .iter()
            .any(|name| name == "citizen:server:impl")
    );
    catalog.retain(|item| item.manifest.name != "citizen:server:impl");
    let error = plan(&catalog, "svadhesive").unwrap_err();
    assert!(
        error.to_string().contains("needs citizen:server:impl"),
        "{error}"
    );
    Ok(())
}
