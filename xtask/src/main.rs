use std::{
    env,
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode},
};

const HELP: &str = "cargo xtask test [--release] [TEST_FILTER]
cargo xtask verify
cargo xtask package DESTINATION (Windows, requires CFX_ESCROW_BRIDGE)";

fn run(program: &str, args: &[&str], extra: &[OsString]) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut command = Command::new(program);
    if program == "powershell.exe" {
        command.env_remove("PSModulePath");
    }
    let status = command
        .current_dir(root)
        .args(args)
        .args(extra)
        .status()
        .map_err(|error| format!("Cannot start {program}: {error}"))?;
    if !status.success() {
        return Err(format!("{program} {} failed ({status})", args.join(" ")));
    }
    Ok(())
}

fn test(args: &[OsString]) -> Result<(), String> {
    run(env!("CARGO"), &["test", "--workspace", "--locked"], args)
}

fn verify() -> Result<(), String> {
    run(env!("CARGO"), &["fmt", "--all", "--", "--check"], &[])?;
    run(
        env!("CARGO"),
        &[
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &[],
    )?;
    test(&[])?;
    test(&["--release".into()])?;
    let python = if cfg!(windows) { "python" } else { "python3" };
    run(
        python,
        &["-B", "-m", "unittest", "discover", "-s", "tests"],
        &[],
    )?;
    run(python, &["-B", "tools/native_inventory.py"], &[])
}

fn execute() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let task = args.next();
    let args: Vec<_> = args.collect();
    let Some(task) = task else {
        println!("{HELP}");
        return Ok(());
    };
    match task.to_str() {
        Some("test") => test(&args),
        Some("verify") if args.is_empty() => verify(),
        Some("package") if args.len() == 1 => {
            if !cfg!(windows) {
                return Err("Packaging requires Windows".into());
            }
            let destination = std::path::absolute(&args[0]).map_err(|err| err.to_string())?;
            run(
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-File",
                    "tools/packaging/package-windows.ps1",
                    "-SingleFile",
                    "-Destination",
                ],
                &[destination.into_os_string()],
            )
        }
        Some("help" | "--help" | "-h") if args.is_empty() => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    if let Err(message) = execute() {
        eprintln!("{message}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
