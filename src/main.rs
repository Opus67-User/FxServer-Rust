mod config;
mod hash;
mod metrics;
mod profiler;
mod resources;
mod scripting;
mod server;
mod watchdog;

use std::{env, sync::LazyLock, time::Instant};

use anyhow::Result;

use crate::config::ServerConfig;

const USAGE: &str = "Usage: fxserver-rust [CONFIG_PATH] [+exec server.cfg] [+set NAME VALUE]...\nWithout arguments, loads server.toml.";
static SERVER_START: LazyLock<Instant> = LazyLock::new(Instant::now);

#[tokio::main]
async fn main() -> Result<()> {
    LazyLock::force(&SERVER_START);
    let args: Vec<_> = env::args_os().skip(1).collect();
    if matches!(args.as_slice(), [arg] if arg == "-h" || arg == "--help") {
        println!("{USAGE}");
        return Ok(());
    }

    let config = ServerConfig::load_args(&args)?;
    server::run(&config).await
}
