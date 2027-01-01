use std::{fs, path::PathBuf, process::Command, sync::OnceLock};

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

pub(super) fn allow(
    command: &mut Command,
    drops_permissions: bool,
    permissions: super::Permissions,
) -> bool {
    static INSTALLED: OnceLock<Option<PathBuf>> = OnceLock::new();
    let workers_could_load_libraries = permissions.worker && !permissions.child_process;
    if workers_could_load_libraries || !drops_permissions {
        return false;
    }
    let installed = INSTALLED.get_or_init(install);
    if let Some(path) = installed {
        command
            .args(["--addons", "--allow-addons", "--disable-warning=PERM0001"])
            .env(PATH_VARIABLE, path);
    }
    installed.is_some()
}
