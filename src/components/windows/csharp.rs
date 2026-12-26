use std::{
    io,
    os::windows::io::{AsRawHandle, RawHandle},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

use super::{
    Artifact,
    escrow::{load_bridge, output_pipe},
    initialize_graph,
};
use crate::escrow::write_packet;

const COMPONENTS: &[&str] = &[
    "vfs:core",
    "vfs:impl:server",
    "citizen:resources:core",
    "citizen:resources:metadata:lua",
    "scripting:server",
    "citizen:scripting:core",
    "citizen:scripting:mono",
    "citizen:scripting:mono-v2",
    "conhost:server",
];

type Run = unsafe extern "C" fn(RawHandle, RawHandle) -> bool;

pub(crate) fn worker(scratch: &Path) -> Result<()> {
    let mut output = output_pipe()?;
    let result = load(scratch);
    let reason = result.as_ref().err().map(|error| format!("{error:#}"));
    write_packet(&mut output, reason.unwrap_or_default().as_bytes())?;
    let (_artifact, run) = result?;
    ensure!(
        unsafe { run(io::stdin().as_raw_handle(), output.as_raw_handle()) },
        "the C# host stopped"
    );
    Ok(())
}

fn load(scratch: &Path) -> Result<(Artifact, Run)> {
    let binary = std::env::current_exe()?;
    let mut artifact = Artifact::verify(binary.parent().context("missing Cfx directory")?)?;
    artifact.verify_mono()?;
    let components = artifact.catalog()?;
    let (module, _dll) = load_bridge(&artifact, scratch)?;
    initialize_graph(&artifact, &components, Some(COMPONENTS))?;
    let run = unsafe { GetProcAddress(module, c"cfx_csharp_run".as_ptr().cast()) }
        .context("missing C# host entry")?;
    Ok((artifact, unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Run>(run)
    }))
}
