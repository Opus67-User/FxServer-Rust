use std::{
    env,
    ffi::{CString, c_char, c_int},
    os::windows::fs::MetadataExt,
    ptr,
};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

use super::{Artifact, EXECUTABLE_LIBRARY, FILE_ATTRIBUTE_REPARSE_POINT, runtime_files};

const TXADMIN_FILES: &str = "citizen/system_resources/monitor/.runtime/";
const MONITOR_SHA256: &str = "0cef0bd197524f97e97f1f907f9b8fbebc06a2e6471fddeb2173143cfa91e07a";

fn monitor_fingerprint(artifact: &Artifact) -> Result<String> {
    let monitor = artifact.root.join("citizen/system_resources/monitor");
    let mut names = Vec::new();
    runtime_files(&artifact.root, &monitor, &mut names)?;
    names.retain(|name| !name.starts_with(TXADMIN_FILES));
    names.sort_unstable();
    Artifact::fingerprint(&artifact.root, names, &mut Vec::new())
}

fn monitor_edited(artifact: &Artifact) -> Result<bool> {
    ensure!(
        artifact.build == 38790,
        "Expected Windows 38790 for txAdmin"
    );
    let mut directory = artifact.root.clone();
    for folder in ["citizen", "system_resources"] {
        directory.push(folder);
        ensure!(
            directory.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Linked txAdmin directory"
        );
    }
    Ok(monitor_fingerprint(artifact).map_or(true, |found| found != MONITOR_SHA256))
}

pub(crate) fn monitor() -> Result<()> {
    let exe = env::current_exe()?;
    let runtime = env::current_dir()?.canonicalize()?;
    let public =
        crate::network::NetworkMode::load(runtime.parent().context("Missing server root")?)?
            == Some(crate::network::NetworkMode::OnlineWithDashboard);
    let valid_interface = if public {
        env::var_os("TXHOST_INTERFACE").is_none()
    } else {
        env::var("TXHOST_INTERFACE").as_deref() == Ok("127.0.0.1")
    };
    ensure!(
        runtime.ends_with("txRuntime")
            && exe.canonicalize()? == runtime.join("FXServer.exe")
            && valid_interface,
        "Start txAdmin from the top-level FXServer.exe"
    );
    let artifact = Artifact::verify(&runtime)?;
    if monitor_edited(&artifact)? {
        unsafe { env::set_var("FXSERVER_PANEL_EDITED", "1") };
    }
    let mut args = [
        exe.to_str().context("Invalid txAdmin executable path")?,
        "--no-global-search-paths",
        "--eval",
        include_str!("../../portable/monitor.cjs"),
    ]
    .into_iter()
    .map(|arg| CString::new(arg).map(CString::into_bytes_with_nul))
    .collect::<Result<Vec<_>, _>>()?;
    let mut argv: Vec<*mut c_char> = args.iter_mut().map(|arg| arg.as_mut_ptr().cast()).collect();
    argv.push(ptr::null_mut());
    let node = artifact.library("libnode22", EXECUTABLE_LIBRARY)?;
    let symbol = unsafe { GetProcAddress(node, c"?Start@node@@YAHHQEAPEAD@Z".as_ptr().cast()) }
        .context("Missing Node 22 entry point for txAdmin")?;
    let start: unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int =
        unsafe { std::mem::transmute(symbol) };
    let code = unsafe { start(args.len() as c_int, argv.as_mut_ptr()) };
    ensure!(code == 0, "txAdmin Node runtime exited with {code}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edited_monitor_is_reported_and_stays_writable() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let artifact = Artifact {
            root: directory.path().canonicalize()?,
            build: 38790,
            files: Vec::new(),
        };
        let monitor = artifact.root.join("citizen/system_resources/monitor");
        std::fs::create_dir_all(&monitor)?;
        std::fs::write(monitor.join("entrypoint.js"), "throw new Error()")?;
        assert!(monitor_edited(&artifact)?);
        let original = monitor_fingerprint(&artifact)?;
        let own = monitor.join(".runtime");
        std::fs::create_dir(&own)?;
        std::fs::write(own.join("icon-b8578dcb3a6516c3.png"), "icon")?;
        std::fs::write(own.join("locale.json"), "{}")?;
        assert_eq!(monitor_fingerprint(&artifact)?, original);
        std::fs::write(monitor.join(".runtime.js"), "added")?;
        assert_ne!(monitor_fingerprint(&artifact)?, original);
        std::fs::remove_file(monitor.join(".runtime.js"))?;
        std::fs::write(monitor.join("entrypoint.js"), "changed")?;
        assert_ne!(monitor_fingerprint(&artifact)?, original);
        Ok(())
    }
}
