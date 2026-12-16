use std::{
    fs::{self, File},
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_reclaims_listener_names_and_delivers_once_after_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let probe = root.join("resources/probe");
    fs::create_dir_all(&probe)?;
    let node = toml::Value::String(std::env::var("NODE_EXECUTABLE")?);
    fs::write(
        root.join("server.toml"),
        format!("bind = '127.0.0.1:0'\nnode_executable = {node}\nstart_resources = ['probe']\n"),
    )?;
    fs::write(
        probe.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nnode_version '22'\nserver_scripts {'test.js', 'test.lua'}",
    )?;
    fs::write(
        probe.join("test.js"),
        r#"
        const removed = () => console.log('probe|unexpected');
        on('probe:batch', start => {
            for (let i = start; i < start + 50; i++) {
                const name = 'probe:' + i;
                on(name, removed);
                removeEventListener(name, removed);
            }
            console.log('probe|batch');
        });
        const remaining = () => console.log('probe|shared');
        on('probe:shared', removed);
        on('probe:shared', remaining);
        removeEventListener('probe:shared', removed);
        const raw = () => console.log('probe|raw');
        const emitter = addRawEventListener('probe:raw', raw);
        on('probe:raw', removed);
        RemoveEventHandler('probe:raw', removed);
        on('probe:replace', () => {
            removeEventListener('probe:shared', remaining);
            on('probe:shared', () => console.log('probe|delivered'));
            emitter.off('probe:raw', raw);
            on('probe:raw', () => console.log('probe|decoded'));
            emitter.on('probe:raw', removed);
            emitter.removeAllListeners('probe:raw');
        });
        "#,
    )?;
    fs::write(
        probe.join("test.lua"),
        r#"
        for start = 1, 1000, 50 do TriggerEvent('probe:batch', start) end
        TriggerEvent('probe:shared')
        TriggerEvent('probe:raw')
        TriggerEvent('probe:replace')
        TriggerEvent('probe:shared')
        TriggerEvent('probe:raw')
        print('probe|done')
        "#,
    )?;
    let path = root.join("server.log");
    let output = File::create(&path)?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
        .arg("server.toml")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()?;
    writeln!(child.stdin.as_mut().unwrap(), "restart probe\nquit")?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            child.kill()?;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let status = child.wait()?;
    let log = fs::read_to_string(path)?;
    ensure!(status.success(), "{log}");
    let markers: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once("probe|").map(|(_, marker)| marker.trim()))
        .collect();
    let mut expected = vec!["batch"; 20];
    expected.extend(["shared", "raw", "delivered", "decoded", "done"]);
    assert_eq!(markers, expected.repeat(2), "{log}");
    Ok(())
}
