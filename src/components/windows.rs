use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Read},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::{self, NonNull},
};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            FindResourceW, GetProcAddress, LOAD_LIBRARY_AS_DATAFILE,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
            LoadResource, LockResource, SizeofResource,
        },
    },
    core::w,
};

use super::{Component, plan};

const FILE_SHARE_READ: u32 = 1;
const EXECUTABLE_LIBRARY: u32 = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;

pub(crate) struct ProcessComponents {
    _instances: Vec<NonNull<c_void>>,
}

struct Artifact {
    root: PathBuf,
    build: u32,
    _files: Vec<File>,
}

impl Artifact {
    fn verify(directory: &Path) -> Result<Self> {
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
        let mut hash = Sha256::new();
        let mut files = Vec::new();
        for name in names {
            let path = root.join(&name);
            let mut file = File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&path)
                .with_context(|| format!("cannot lock {name}"))?;
            let mut digest = Sha256::new();
            let mut buffer = [0; 65536];
            loop {
                let count = file.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                digest.update(&buffer[..count]);
            }
            hash.update(name.as_bytes());
            hash.update([0]);
            hash.update(digest.finalize());
            files.push(file);
        }
        let fingerprint: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let build = match fingerprint.as_str() {
            "c666d3528bcc1f049668193d97332bc853671c92b1abd5e6e49392601b9df5c1" => 38781,
            "5ee9648956501050a0e5e1c8a8b692291234f6a1be6396d46c2221f787211093" => 38790,
            _ => bail!("unrecognized Windows component set, no DLLs loaded"),
        };
        Ok(Self {
            root,
            build,
            _files: files,
        })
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

pub(crate) fn load(directory: &Path) -> Result<ProcessComponents> {
    let artifact = Artifact::verify(directory)?;
    let names: Vec<String> =
        serde_json::from_slice(&fs::read(artifact.root.join("components.json"))?)?;
    let components = names
        .iter()
        .map(|name| artifact.manifest(name))
        .collect::<Result<Vec<_>>>()?;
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
        _instances: instances,
    })
}
