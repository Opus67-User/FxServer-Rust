mod config;
mod hash;
mod resources;
mod scripting;
mod server;

use std::{env, path::Path};

use anyhow::{Result, ensure};

use crate::config::ServerConfig;

const USAGE: &str = "Usage: fxserver-rust [CONFIG_PATH] (default: server.toml)";

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let config_path = args.next().unwrap_or_else(|| "server.toml".into());
    ensure!(args.next().is_none(), "{USAGE}");
    if config_path == "-h" || config_path == "--help" {
        println!("{USAGE}");
        return Ok(());
    }

    let config = ServerConfig::load(Path::new(&config_path))?;
    server::run(&config).await
}
