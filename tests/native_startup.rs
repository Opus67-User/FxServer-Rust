use std::{
    fs::{self, File},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

const COMPLETION_GROUPS: [&str; 6] = [
    "IsDuplicityVersion, GetGameName, GetHashKey",
    "GetNumResources, GetResourceByFindIndex",
    "GetConvar, GetConvarInt, GetConvarBool",
    "GetGameBuildNumber, GetConvarFloat",
    "GetNumResourceMetadata, GetResourceMetadata",
    "GetGameTimer, GetInstanceId, GetResourcePath, LoadResourceFile, SaveResourceFile",
];
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);

struct ServerProcess(Child);

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn runs_the_multi_native_lua_resource_through_the_server_cli() -> Result<()> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native-parity.toml");
    let logs = tempfile::tempdir()?;
    let stdout_path = logs.path().join("stdout.log");
    let stderr_path = logs.path().join("stderr.log");
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .current_dir(logs.path())
            .stdin(Stdio::null())
            .stdout(File::create(&stdout_path)?)
            .stderr(File::create(&stderr_path)?)
            .spawn()
            .context("could not launch the FXServer Rust executable")?,
    );

    let result = verify_startup(&mut server.0, &stdout_path);
    drop(server);

    result.with_context(|| {
        let read_log = |path| match fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => format!("<could not read log: {error}>"),
        };
        format!(
            "server startup smoke test failed\nstdout:\n{}\nstderr:\n{}",
            read_log(&stdout_path),
            read_log(&stderr_path),
        )
    })
}

fn verify_startup(server: &mut Child, stdout_path: &Path) -> Result<()> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(status) = server.try_wait()? {
            bail!("server exited before startup completed with {status}");
        }
        let output = fs::read(stdout_path)?;
        let stdout = String::from_utf8_lossy(&output);
        if let Some(startup_line) = stdout
            .lines()
            .position(|line| line.starts_with("FxServer-Rust HTTP status listening on "))
        {
            let script_output = stdout.lines().take(startup_line);
            for group in COMPLETION_GROUPS {
                let expected = format!("[native-parity] passed {group}");
                ensure!(
                    script_output
                        .clone()
                        .filter(|line| *line == expected)
                        .count()
                        == 1,
                    "expected one completion marker for {group} before the listener started"
                );
            }
            ensure!(
                script_output.clone().any(|line| line
                    == "[native-parity] value resource.state_own string 0x7374617274696e67"),
                "expected GetResourceState to return 'starting' during the startup script"
            );
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "server did not report startup within {STARTUP_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
