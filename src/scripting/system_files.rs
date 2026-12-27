use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, ensure};
use mlua::{Function, Lua};
use sha2::{Digest, Sha256};

const SOURCE: &str = "https://raw.githubusercontent.com/citizenfx/fivem/7ed0acb05ce13a581b6b244ccddee724dfe4a9ea/data/shared/citizen/scripting/lua";
const FOLDER: &str = "citizen/scripting/lua";

pub(super) static NATIVES_LOADER: SystemFile = SystemFile::new(
    "natives_loader.lua",
    "99839961dbea0ee29c54924f9931842efd9723bada5e9bd5971af9578f3adebf",
);
static DEFERRED: SystemFile = SystemFile::new(
    "deferred.lua",
    "374d1d8104267a4d102df22f9a0a7d2d441a23f77142df2ee4ebdb51268de8d7",
);
static SCHEDULER: SystemFile = SystemFile::new(
    "scheduler.lua",
    "edd102feb7db9793c88d027f742219f892a4f0fa02ea6925da4605b0deeb0677",
);
static GRAPH: SystemFile = SystemFile::new(
    "graph.lua",
    "9ac50956bcbd9d60be8483de078280b87a7a721c39b8e49174bb9e5dd07749d8",
);

pub(super) struct SystemFile {
    name: &'static str,
    hash: &'static str,
    bytecode: OnceLock<std::result::Result<Box<[u8]>, String>>,
}

fn verified(file: &SystemFile, bytes: Vec<u8>) -> Option<Vec<u8>> {
    let mut bytes = bytes;
    bytes.retain(|byte| *byte != b'\r');
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (hash == file.hash).then_some(bytes)
}

fn installed_folders() -> Vec<PathBuf> {
    let executable = std::env::current_exe().ok();
    let directory = executable.as_deref().and_then(Path::parent);
    directory
        .into_iter()
        .flat_map(|directory| {
            [
                directory.join(FOLDER),
                directory.join("txRuntime").join(FOLDER),
                directory.with_file_name("txRuntime").join(FOLDER),
            ]
        })
        .collect()
}

fn cache_folder() -> Option<PathBuf> {
    Some(server_cache()?.join("citizen-scripting-lua"))
}

pub(super) fn server_cache() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    Some(if cfg!(windows) {
        variable("LOCALAPPDATA")?.join("FxServer-Rust")
    } else {
        variable("XDG_CACHE_HOME")
            .or_else(|| Some(variable("HOME")?.join(".cache")))?
            .join("fxserver-rust")
    })
}

impl SystemFile {
    const fn new(name: &'static str, hash: &'static str) -> Self {
        Self {
            name,
            hash,
            bytecode: OnceLock::new(),
        }
    }

    fn read(&self) -> Result<Vec<u8>> {
        let cache = cache_folder();
        let found = installed_folders()
            .iter()
            .chain(&cache)
            .filter_map(|folder| std::fs::read(folder.join(self.name)).ok())
            .find_map(|bytes| verified(self, bytes));
        if let Some(bytes) = found {
            return Ok(bytes);
        }
        self.fetch(cache.as_deref()).with_context(|| {
            format!(
                "The original Cfx script file {} is missing. Start FXServer.exe once without arguments, or copy the citizen folder of an original FXServer beside this server",
                self.name
            )
        })
    }

    fn fetch(&self, cache: Option<&Path>) -> Result<Vec<u8>> {
        let folder = cache.context("no cache folder")?;
        std::fs::create_dir_all(folder)?;
        let staged = tempfile::NamedTempFile::new_in(folder)?.into_temp_path();
        let url = format!("{SOURCE}/{}", self.name);
        crate::portable::download_file(&url, &staged, self.name)?;
        let bytes = verified(self, std::fs::read(&staged)?);
        ensure!(bytes.is_some(), "{} has an unexpected SHA-256", self.name);
        staged.persist(folder.join(self.name))?;
        bytes.context("missing file")
    }

    pub(super) fn load(&self, lua: &Lua) -> Result<Function> {
        let name = format!("@citizen:/scripting/lua/{}", self.name);
        let bytecode = self.bytecode.get_or_init(|| {
            self.read()
                .and_then(|source| Ok(super::builtin::compile(&source, &name)?))
                .map_err(|error| format!("{error:#}"))
        });
        let bytecode = bytecode
            .as_deref()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        Ok(super::builtin::load_bytecode(lua, bytecode, &name)?)
    }

    pub(super) fn run(&self, lua: &Lua) -> Result<()> {
        self.load(lua)?
            .call::<()>(())
            .with_context(|| format!("could not run {}", self.name))
    }
}

pub(super) fn run_scheduler(lua: &Lua) -> Result<()> {
    let _entered = super::script_host::enter(lua);
    DEFERRED.run(lua)?;
    SCHEDULER.run(lua)?;
    super::script_host::finish_loading(lua)?;
    Ok(())
}

pub(super) fn run_graph(lua: &Lua) -> Result<()> {
    GRAPH.run(lua)
}
