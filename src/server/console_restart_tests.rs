use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[tokio::test]
async fn piped_console_survives_restart() -> Result<()> {
    const CHILD: &str = "FXSERVER_CONSOLE_RESTART_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let directory = tempfile::tempdir()?;
        for index in 1..=2 {
            let mut config = ServerConfig::default();
            config.bind.set_port(0);
            config.resources_dir = directory.path().to_owned();
            config.server_root = directory.path().to_owned();
            let server = run(config, None);
            tokio::pin!(server);
            tokio::select! {
                result = &mut server => panic!("early exit {index}: {result:?}"),
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
            println!("ready-{index}");
            tokio::time::timeout(Duration::from_secs(5), server).await??;
        }
        return Ok(());
    }

    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "server::console_restart_tests::piped_console_survives_restart",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut count = 0;
    let mut exits = Vec::new();
    for line in io::BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line?;
        println!("{line}");
        if let Some(reason) = line.strip_prefix("-> Quitting: ") {
            exits.push(reason.to_owned());
        }
        if line.ends_with(&format!("ready-{}", count + 1)) {
            count += 1;
            writeln!(child.stdin.as_mut().unwrap(), "quit run{count}")?;
        }
    }
    assert!(child.wait()?.success());
    assert_eq!(count, 2);
    assert_eq!(exits, ["run1", "run2"]);
    Ok(())
}
