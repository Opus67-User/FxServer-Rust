#[cfg(not(test))]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::console::output::print(
            $crate::console::output::Stream::Output,
            format_args!($($arg)*),
        )
    };
}
#[cfg(not(test))]
macro_rules! println {
    ($($arg:tt)*) => {
        print!("{}\n", format_args!($($arg)*))
    };
}
#[cfg(not(test))]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        $crate::console::output::print(
            $crate::console::output::Stream::Error,
            format_args!("{}\n", format_args!($($arg)*)),
        )
    };
}

mod allocator;
#[cfg(any(
    target_os = "linux",
    test,
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
mod components;
mod config;
mod console;
mod contained_file;
mod diagnostics;
mod escrow;
mod hash;
mod metrics;
mod network;
#[cfg(all(
    fxserver_escrow_host,
    any(target_feature = "crt-static", fxserver_bundle, not(cfx_escrow_bridge))
))]
compile_error!(
    "The embedded Escrow host requires the shared MSVC runtime and the Cfx bridge without the launcher bundle"
);

mod performance;
mod portable;
mod profiler;
mod resources;
mod scripting;
mod server;
mod startup_profile;
mod structured_trace;
mod watchdog;

use std::{
    env,
    process::ExitCode,
    sync::LazyLock,
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::config::ServerConfig;

const USAGE: &str = "Usage: fxserver-rust [--cfx-components DIR | --cfx-init | --cfx-escrow] [CONFIG_PATH] [+exec server.cfg] [+set NAME VALUE]...\nWithout arguments, loads server.toml.\n--cfx-components loads verified Windows x64 component factories only.\n--cfx-init initializes the verified components beside the Rust executable through CoreRT.\nThese two modes leave licensing, anti-cheat and Asset Escrow inactive.\n--cfx-escrow uses the original Cfx components for licensing, signed admission and client assets on loopback.\nAll component modes run the Rust game host directly and skip portable setup and txAdmin.";
#[global_allocator]
static ALLOCATOR: allocator::Allocator = allocator::Allocator;
static SERVER_START: LazyLock<Instant> = LazyLock::new(Instant::now);

pub(crate) fn release_free_memory() {
    unsafe extern "C" {
        fn mi_collect(force: bool);
    }
    unsafe { mi_collect(true) };
}

fn main() -> ExitCode {
    LazyLock::force(&SERVER_START);
    console::output::install_panic_hook();
    diagnostics::install();
    let code = match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:?}");
            ExitCode::FAILURE
        }
    };
    console::output::flush(Duration::from_secs(5));
    code
}

fn start() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|flag| flag == "--pack-fog-of-war") {
        let [_, input, output] = args.as_slice() else {
            anyhow::bail!("Usage: fxserver-rust --pack-fog-of-war INPUT_FILE OUTPUT_FILE");
        };
        return server::pack_fog_of_war(input.as_ref(), output.as_ref());
    }
    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
    ))]
    if matches!(args.as_slice(), [flag] if flag == "--txadmin-password") {
        return scripting::txadmin::password_request();
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    if matches!(args.as_slice(), [flag] if flag == "--txadmin-monitor") {
        return components::windows::monitor();
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    if let [flag, requests] = args.as_slice()
        && flag == "--cfx-escrow-worker"
    {
        return components::windows::worker(requests.as_ref());
    }
    #[cfg(target_os = "linux")]
    if let [flag, requests] = args.as_slice()
        && flag == "--cfx-escrow-worker"
    {
        return components::linux::worker(requests.as_ref());
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    if let [flag, scratch] = args.as_slice()
        && flag == "--cfx-csharp-worker"
    {
        return components::windows::csharp_worker(scratch.as_ref());
    }
    if matches!(args.as_slice(), [arg] if arg == "-h" || arg == "--help") {
        #[cfg(fxserver_bundle)]
        println!(
            "FXServer.exe asks for Local or Online on first launch. Use --network-setup to change the selection. It starts txAdmin with the bundled Node 22 runtime. Use --txadmin-cfx for the original dashboard host, --setup to prepare the folder, +exec server.cfg for standalone, --escrow for licensed local resources, or --install-wmic for optional process statistics."
        );
        println!("{USAGE}");
        println!(
            "--pack-fog-of-war INPUT_FILE OUTPUT_FILE writes a new compact OneSync collision map from a raw or packed file."
        );
        return Ok(());
    }

    startup_profile::init();
    if let [flag, tail @ ..] = args.as_slice()
        && flag == "--cfx-escrow"
    {
        console::init(false);
        let config = escrow::configure(tail)?;
        return run(config, None);
    }

    let (directory, initialize, args) = match args.as_slice() {
        [flag, tail @ ..] if flag == "--cfx-init" => {
            let mut path = env::current_exe()?;
            anyhow::ensure!(path.pop(), "missing executable directory");
            (Some(path), true, tail)
        }
        [flag, rest @ ..] if flag == "--cfx-components" => {
            let Some((directory, tail)) = rest.split_first() else {
                anyhow::bail!("--cfx-components needs an extracted Windows artifact directory");
            };
            (Some(std::path::PathBuf::from(directory)), false, tail)
        }
        args => (None, false, args),
    };
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")))]
    if directory.is_some() || initialize {
        anyhow::bail!("Cfx components require Windows x64 MSVC");
    }
    let package = if directory.is_some() {
        None
    } else {
        match portable::launch(args)? {
            portable::Launch::Dashboard => return Ok(()),
            portable::Launch::Game(package) => package,
            #[cfg(not(fxserver_bundle))]
            portable::Launch::Managed(root) => {
                let config = escrow::configure_game(args, Some(&root), true)?;
                start_trace();
                return run(config, None);
            }
        }
    };
    start_trace();
    let config = ServerConfig::load_args(args, package.as_deref())?;
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    let _components = directory
        .as_deref()
        .map(|path| components::windows::load(path, initialize))
        .transpose()?;
    let citizen = directory
        .filter(|_| initialize)
        .map(|path| path.join("citizen"));
    run(config, citizen)
}

fn start_trace() {
    if let Err(error) = structured_trace::init() {
        eprintln!("Could not start structured trace output: {error}");
    }
}

#[tokio::main]
async fn run(config: ServerConfig, citizen: Option<std::path::PathBuf>) -> Result<()> {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
    let result = server::run(config, citizen.as_deref()).await;
    structured_trace::shutdown();
    result
}
