use std::{
    fs::{self, File},
    io::{self, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;

#[test]
fn watchdog_exits_with_an_unread_full_stderr_pipe() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let resource = root.join("resources/probe");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        r#"
CreateThread(function()
    Wait(100)
    print("ENTERING_STALL")
    for index = 1, 1000 do
        GetPasswordHash("watchdog test input")
    end
end)
"#,
    )?;
    fs::write(
        root.join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['probe']\n\
         [watchdog]\nwarn_after_ms = 200\nshutdown_after_ms = 700\n",
    )?;
    let log = root.join("stdout.log");
    let (reader, mut writer) = io::pipe()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
        .arg(root.join("server.toml"))
        .current_dir(root)
        .env("FXSERVER_CRASH_DIR", root)
        .stdin(Stdio::piped())
        .stdout(File::create(&log)?)
        .stderr(writer.try_clone()?)
        .spawn()?;
    let startup = Instant::now();
    while !fs::read_to_string(&log)?.contains("ENTERING_STALL") {
        if child.try_wait()?.is_some() || startup.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            child.wait()?;
            anyhow::bail!("script did not enter the stalled callback");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let started = Instant::now();
    let fill = thread::spawn(move || writer.write_all(&vec![0; 4 * 1024 * 1024]));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > Duration::from_millis(1500) {
            let _ = child.kill();
            child.wait()?;
            anyhow::bail!("watchdog missed the 700 ms shutdown deadline with blocked stderr");
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert!(!fill.is_finished());
    drop(reader);
    assert_eq!(
        fill.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(status.code(), Some(70));
    let report = fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .expect("missing watchdog crash report");
    let data: serde_json::Value = serde_json::from_slice(&fs::read(report)?)?;
    assert_eq!(data["event"], "svMain");
    Ok(())
}
