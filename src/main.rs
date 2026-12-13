mod config;
mod hash;
mod metrics;
mod portable;
mod profiler;
mod resources;
mod scripting;
mod server;
mod structured_trace;
mod watchdog;

use std::{env, sync::LazyLock, time::Instant};

use anyhow::Result;

use crate::config::ServerConfig;

const USAGE: &str = "Usage: fxserver-rust [CONFIG_PATH] [+exec server.cfg] [+set NAME VALUE]...\nWithout arguments, loads server.toml.";
static SERVER_START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn main() -> Result<()> {
    LazyLock::force(&SERVER_START);
    let args: Vec<_> = env::args_os().skip(1).collect();
    if matches!(args.as_slice(), [arg] if arg == "-h" || arg == "--help") {
        println!("{USAGE}");
        return Ok(());
    }

    let package = match portable::launch(&args)? {
        portable::Launch::Dashboard => return Ok(()),
        portable::Launch::Game(package) => package,
    };
    if let Err(error) = structured_trace::init() {
        eprintln!("Could not start structured trace output: {error}");
    }
    let config = ServerConfig::load_args(&args, package.as_deref())?;
    run(config)
}

#[tokio::main]
async fn run(config: ServerConfig) -> Result<()> {
    server::run(&config).await
}
