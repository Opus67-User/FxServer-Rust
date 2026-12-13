#[cfg(any(
    test,
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
mod components;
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

const USAGE: &str = "Usage: fxserver-rust [--cfx-components DIR] [CONFIG_PATH] [+exec server.cfg] [+set NAME VALUE]...\nWithout arguments, loads server.toml.\n--cfx-components loads verified Windows x64 component factories only. No license, anti-cheat or Asset Escrow activation.";
static SERVER_START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn main() -> Result<()> {
    LazyLock::force(&SERVER_START);
    let args: Vec<_> = env::args_os().skip(1).collect();
    if matches!(args.as_slice(), [arg] if arg == "-h" || arg == "--help") {
        println!("{USAGE}");
        #[cfg(windows)]
        println!("-fxdk PIPE_SUFFIX starts the loopback FxDK resource controller.");
        return Ok(());
    }

    #[cfg(windows)]
    if let [flag, suffix] = args.as_slice()
        && flag == "-fxdk"
    {
        return run(server::fxdk::configuration(suffix)?);
    }

    let (directory, args) = match args.as_slice() {
        [flag, rest @ ..] if flag == "--cfx-components" => {
            let Some((directory, tail)) = rest.split_first() else {
                anyhow::bail!("--cfx-components needs an extracted Windows artifact directory");
            };
            (Some(directory), tail)
        }
        args => (None, args),
    };
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")))]
    if directory.is_some() {
        anyhow::bail!("--cfx-components requires Windows x64 MSVC");
    }
    let package = match portable::launch(args)? {
        portable::Launch::Dashboard => return Ok(()),
        portable::Launch::Game(package) => package,
    };
    if let Err(error) = structured_trace::init() {
        eprintln!("Could not start structured trace output: {error}");
    }
    let config = ServerConfig::load_args(args, package.as_deref())?;
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    let _components = directory
        .map(|path| components::windows::load(path.as_ref()))
        .transpose()?;
    run(config)
}

#[tokio::main]
async fn run(config: ServerConfig) -> Result<()> {
    server::run(&config).await
}
