use std::{env, ffi::OsString, path::PathBuf};

use anyhow::{Context, Result, ensure};
#[cfg(not(fxserver_bundle))]
use std::path::Path;
pub(crate) mod fog;
#[cfg(all(target_os = "linux", not(fxserver_bundle)))]
mod linux;
#[cfg(any(fxserver_bundle, target_os = "linux"))]
#[cfg_attr(not(fxserver_bundle), allow(dead_code))]
mod setup;
#[cfg(fxserver_bundle)]
mod single;
mod transfer;
pub(crate) mod update;

pub(crate) const RUNTIME: &str = if cfg!(target_os = "linux") {
    "cfx"
} else {
    "txRuntime"
};

pub(crate) fn download_file(url: &str, path: &std::path::Path, name: &str) -> Result<()> {
    transfer::transfer(url, path, name, None, |_| {})
}

pub(crate) enum Launch {
    Dashboard,
    Game(Option<PathBuf>),
    #[cfg(not(fxserver_bundle))]
    Managed(PathBuf),
}

fn dashboard_port(args: &[OsString]) -> Result<Option<u16>> {
    if args.is_empty() {
        return Ok(Some(40120));
    }
    let mut port = None;
    for setting in args.chunks(3) {
        let [set, key, value] = setting else {
            return Ok(None);
        };
        if set != "+set" || !key.eq_ignore_ascii_case("txAdminPort") {
            return Ok(None);
        }
        let number = value
            .to_str()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port > 0)
            .context("Invalid txAdmin port")?;
        port = Some(number);
    }
    Ok(port)
}

#[derive(Debug, PartialEq)]
struct Dashboard {
    port: u16,
    use_cfx: bool,
}

fn dashboard_options(args: &[OsString]) -> Result<Option<Dashboard>> {
    let use_cfx = args.first().is_some_and(|flag| flag == "--txadmin-cfx");
    let port = dashboard_port(if use_cfx { &args[1..] } else { args })?;
    ensure!(
        !use_cfx || port.is_some(),
        "--txadmin-cfx only accepts +set txAdminPort PORT"
    );
    Ok(port.map(|port| Dashboard { port, use_cfx }))
}

#[cfg(not(fxserver_bundle))]
fn package_root(exe: &Path, child: bool) -> Option<&Path> {
    let dir = exe.parent()?;
    if child && dir.ends_with("txRuntime") {
        return dir.parent().filter(|root| {
            cfg!(fxserver_escrow_host) || root.join("portable-setup.exe").is_file()
        });
    }
    if exe.file_name()?.eq_ignore_ascii_case("FXServer.exe")
        && dir.join("portable-setup.exe").is_file()
    {
        return Some(dir);
    }
    None
}

pub(crate) fn launch(args: &[OsString]) -> Result<Launch> {
    let exe = env::current_exe()?;
    let child = args.windows(3).any(|setting| {
        setting[0] == "+set"
            && setting[1].eq_ignore_ascii_case("txAdminServerMode")
            && setting[2].eq_ignore_ascii_case("true")
    });
    crate::console::init(child);
    #[cfg(fxserver_bundle)]
    {
        single::launch(&exe, args, child)
    }

    #[cfg(not(fxserver_bundle))]
    legacy(&exe, args, child)
}

#[cfg(not(fxserver_bundle))]
fn legacy(exe: &Path, args: &[OsString], child: bool) -> Result<Launch> {
    #[cfg(target_os = "linux")]
    if let Some(directory) = exe.parent()
        && directory.join("start.sh").is_file()
        && directory.join("node").is_file()
    {
        if let [flag, options @ ..] = args
            && flag == "--txadmin"
        {
            let port = dashboard_port(options)?.context("Expected +set txAdminPort PORT")?;
            linux::dashboard(directory, port)?;
            return Ok(Launch::Dashboard);
        }
        return Ok(if child {
            Launch::Managed(directory.to_owned())
        } else {
            Launch::Game(Some(directory.to_owned()))
        });
    }
    let Some(package) = package_root(exe, child) else {
        return Ok(Launch::Game(None));
    };
    if child && exe.parent().is_some_and(|path| path.ends_with("txRuntime")) {
        return Ok(Launch::Managed(package.to_owned()));
    }
    {
        let mut setup = std::process::Command::new(package.join("portable-setup.exe"));
        setup.current_dir(package);
        let dashboard = dashboard_options(args)?;
        if let Some(options) = &dashboard {
            setup.arg("txadmin").arg(options.port.to_string());
            if options.use_cfx {
                setup.arg("--txadmin-cfx");
            }
        }
        let result = setup.status().context("Failed to launch portable setup")?;
        ensure!(result.success(), "Portable setup exited with {result}");
        if dashboard.is_some() {
            return Ok(Launch::Dashboard);
        }
    }
    Ok(Launch::Game(Some(package.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_dashboard_defaults_to_node_and_accepts_explicit_cfx_host() -> Result<()> {
        assert_eq!(
            dashboard_options(&[])?,
            Some(Dashboard {
                port: 40120,
                use_cfx: false
            })
        );
        assert_eq!(
            dashboard_options(
                &["--txadmin-cfx", "+set", "txAdminPort", "40200"].map(OsString::from)
            )?,
            Some(Dashboard {
                port: 40200,
                use_cfx: true
            })
        );
        assert!(
            dashboard_options(&["--txadmin-cfx", "+exec", "server.cfg"].map(OsString::from))
                .is_err()
        );
        assert_eq!(
            dashboard_options(&["+exec", "server.cfg"].map(OsString::from))?,
            None
        );
        Ok(())
    }

    #[test]
    fn only_a_dashboard_launch_consumes_the_panel_port() -> Result<()> {
        assert_eq!(dashboard_port(&[])?, Some(40120));
        assert_eq!(
            dashboard_port(&["+set", "txAdminPort", "40200"].map(OsString::from))?,
            Some(40200)
        );
        assert_eq!(
            dashboard_port(
                &["+set", "txAdminPort", "40200", "+exec", "server.cfg"].map(OsString::from)
            )?,
            None
        );
        assert!(dashboard_port(&["+set", "txAdminPort", "0"].map(OsString::from)).is_err());
        Ok(())
    }

    #[cfg(not(fxserver_bundle))]
    #[test]
    fn package_is_resolved_relative_to_the_binary() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let direct = root.join("FXServer.exe");
        let child = root.join("txRuntime/FXServer.exe");
        assert!(package_root(&direct, false).is_none());
        std::fs::write(root.join("portable-setup.exe"), [])?;
        assert_eq!(package_root(&direct, false), Some(root));
        assert_eq!(package_root(&child, true), Some(root));
        assert!(package_root(&child, false).is_none());
        assert!(package_root(&root.join("fxserver-rust.exe"), false).is_none());
        Ok(())
    }
}
