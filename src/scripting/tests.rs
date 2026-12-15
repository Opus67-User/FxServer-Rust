mod codecs;
mod hooks;
mod lua;
mod resources;
mod startup;

use std::fs;

use super::*;
use crate::config::{ServerConfig, StartupState};

fn write_manifest(path: PathBuf, declarations: &str) -> std::io::Result<()> {
    fs::write(
        path,
        format!("fx_version 'cerulean'\ngame 'gta5'\n{declarations}"),
    )
}

fn start_scripts(catalog: &ResourceCatalog, requested: &[&str]) -> Result<ScriptRuntime> {
    let mut config = ServerConfig::default();
    config
        .start_resources
        .extend(requested.iter().map(|&name| name.to_owned()));
    ScriptRuntime::start(catalog, &config)
}

fn verify_resource_assertions(runtime: &ScriptRuntime) -> Result<()> {
    for resource in runtime.lifecycle.resources.borrow().iter() {
        ensure!(
            resource
                .test_lua()
                .globals()
                .get::<bool>("fixture_verified")
                .unwrap_or(false),
            "Lua checks did not finish in {:?}",
            resource.name
        );
    }
    Ok(())
}
