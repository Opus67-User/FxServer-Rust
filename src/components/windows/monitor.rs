use std::{
    env,
    ffi::{CString, c_char, c_int},
    os::windows::fs::MetadataExt,
    ptr,
};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

use super::{Artifact, EXECUTABLE_LIBRARY, FILE_ATTRIBUTE_REPARSE_POINT, runtime_files};

fn verify_monitor(artifact: &mut Artifact) -> Result<()> {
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
    let mut names = Vec::new();
    runtime_files(&artifact.root, &directory.join("monitor"), &mut names)?;
    names.sort_unstable();
    ensure!(
        Artifact::fingerprint(&artifact.root, names, &mut artifact.files)?
            == "0cef0bd197524f97e97f1f907f9b8fbebc06a2e6471fddeb2173143cfa91e07a",
        "Expected the original txAdmin 8.1.3 resource"
    );
    Ok(())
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
    let mut artifact = Artifact::verify(&runtime)?;
    verify_monitor(&mut artifact)?;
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
    fn refuses_incomplete_monitor_before_starting_node() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut artifact = Artifact {
            root: directory.path().canonicalize()?,
            build: 38790,
            files: Vec::new(),
        };
        let monitor = artifact.root.join("citizen/system_resources/monitor");
        std::fs::create_dir_all(&monitor)?;
        std::fs::write(monitor.join("entrypoint.js"), "throw new Error()")?;
        let error = verify_monitor(&mut artifact).unwrap_err();
        assert!(error.to_string().contains("original txAdmin 8.1.3"));
        Ok(())
    }
}
