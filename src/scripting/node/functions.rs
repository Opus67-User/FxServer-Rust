use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, OnceLock},
};

use sha2::{Digest, Sha256};

static LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/node_functions.node"));
const PATH_VARIABLE: &str = "FXSERVER_NODE_FUNCTIONS";

fn install() -> Option<PathBuf> {
    let hash: String = Sha256::digest(LIBRARY)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let folder = super::super::system_files::server_cache()?.join("node-functions");
    let path = folder.join(format!("{hash}.node"));
    if fs::read(&path).is_ok_and(|bytes| bytes == LIBRARY) {
        return Some(path);
    }
    fs::create_dir_all(&folder).ok()?;
    let partial = folder.join(format!("{hash}.{}.tmp", std::process::id()));
    fs::write(&partial, LIBRARY).ok()?;
    let installed = fs::rename(&partial, &path).is_ok();
    if !installed {
        let _ = fs::remove_file(&partial);
    }
    fs::read(&path)
        .is_ok_and(|bytes| bytes == LIBRARY)
        .then_some(path)
}

fn can_drop_permission(executable: &Path) -> bool {
    static KNOWN: Mutex<Option<HashMap<PathBuf, bool>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    let known = known.get_or_insert_default();
    if let Some(answer) = known.get(executable) {
        return *answer;
    }
    let answer = super::node_command(executable).is_ok_and(|mut command: Command| {
        command
            .args(["-p", "typeof process.permission.drop"])
            .output()
            .is_ok_and(|output| output.stdout.starts_with(b"function"))
    });
    known.insert(executable.to_owned(), answer);
    answer
}

pub(super) fn allow(command: &mut Command, executable: &Path, permissions: super::Permissions) {
    static INSTALLED: OnceLock<Option<PathBuf>> = OnceLock::new();
    let workers_could_load_libraries = permissions.worker && !permissions.child_process;
    if workers_could_load_libraries || !can_drop_permission(executable) {
        return;
    }
    if let Some(path) = INSTALLED.get_or_init(install) {
        command
            .args(["--addons", "--allow-addons", "--disable-warning=PERM0001"])
            .env(PATH_VARIABLE, path);
    }
}
