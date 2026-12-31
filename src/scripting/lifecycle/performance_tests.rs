use super::*;
use crate::{
    config::StartupState,
    performance::{ResourceRow, Snapshot},
    scripting::administration::CommandRequest,
    server::ClientEvent,
};

const SPIN: &str = "local function spin(seconds)
    local finish = os.microtime() + seconds * 1000000
    while os.microtime() < finish do end
end\n";

fn runtime(
    folder: &std::path::Path,
    scripts: &[(&str, &str, String)],
) -> Result<(ScriptRuntime, mpsc::Receiver<ServerEvent>)> {
    let mut config = ServerConfig::default();
    config.node_executable = std::env::var_os("NODE_EXECUTABLE").map(Into::into);
    for (name, file, source) in scripts {
        let directory = folder.join(name);
        std::fs::create_dir(&directory)?;
        std::fs::write(
            directory.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\nserver_script '{file}'"),
        )?;
        std::fs::write(directory.join(file), source)?;
        config.start_resources.push((*name).into());
    }
    let resources = folder.canonicalize()?;
    let state = StartupState::new(&config);
    let (send, sent) = mpsc::channel(4);
    let runtime = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&resources)?,
        &config,
        state,
        None,
        Some(send),
        None,
    )?;
    Ok((runtime, sent))
}

fn sample(runtime: &mut ScriptRuntime) -> Arc<Snapshot> {
    let sampled = runtime.report.as_ref().expect("an open page").sampled;
    runtime.publish_performance(sampled + Duration::from_secs(1));
    let state = StartupState::read(&runtime.state);
    state.performance.snapshot().expect("an open page")
}

fn row<'a>(snapshot: &'a Snapshot, name: &str) -> &'a ResourceRow {
    let mut rows = snapshot.resources.iter();
    rows.find(|row| row.name == name).expect("a resource row")
}

#[test]
fn time_and_bytes_go_to_the_resource_and_event_that_used_them() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let outer = "RegisterNetEvent('work', function()
        spin(0.01)
        exports.inner:slow()
        TriggerEvent('nested')
        TriggerClientEvent('answer', 1, 'text')
    end)";
    let inner = "exports('slow', function() spin(0.04) end)
    AddEventHandler('nested', function() spin(0.02) end)";
    let (mut runtime, _sent) = runtime(
        folder.path(),
        &[
            ("inner", "server.lua", format!("{SPIN}{inner}")),
            ("outer", "server.lua", format!("{SPIN}{outer}")),
        ],
    )?;
    runtime.open_performance_page();
    sample(&mut runtime);
    let started = Instant::now();
    for name in [b"work".as_slice(), b"nobody listens"] {
        runtime.registry.events.trigger_network(&ClientEvent {
            source: 1,
            name: name.to_vec(),
            payload: vec![0x90],
        });
    }
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let snapshot = sample(&mut runtime);
    let event = |name: &str| {
        let mut rows = snapshot.events.iter();
        rows.find(|row| row.name.as_deref() == Some(name))
    };
    assert!(event("nobody listens").is_none());
    let (work, nested) = (event("work").unwrap(), event("nested").unwrap());
    let outer = row(&snapshot, "outer");
    let inner = row(&snapshot, "inner");
    assert_eq!((work.calls, nested.calls), (1, 1));
    assert_eq!((work.bytes_in, nested.bytes_in), (5, 0));
    assert_eq!((outer.events_in, outer.bytes_in), (1.0, 5.0));
    assert_eq!((outer.events_out, inner.events_out), (1.0, 0.0));
    assert_eq!(event("answer").unwrap().sent, 1);
    assert_eq!(inner.events_in, 0.0);
    assert!(inner.longest >= 39.0, "{}", inner.longest);
    assert!(work.longest >= 49.0, "{}", work.longest);
    let own = 9.0..=work.longest - 39.0;
    assert!(own.contains(&outer.longest), "{}", outer.longest);
    assert!(work.cpu > nested.cpu && nested.cpu > 0.0);
    let events: f64 = snapshot.events.iter().map(|row| row.cpu).sum();
    assert!(events <= elapsed + 1.0, "{events} {elapsed}");
    let resources = outer.cpu + inner.cpu;
    assert!((events - resources).abs() < 0.1, "{events} {resources}");
    assert_eq!(work.resource.as_deref(), Some("inner"));
    assert!(outer.cpu > 0.0 && inner.cpu > outer.cpu);
    assert!(outer.memory > 0 && outer.process.is_none());
    Ok(())
}

#[tokio::test]
async fn the_terminal_opens_and_closes_the_page() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let script = "RegisterCommand('check', function() ran = true end)";
    let (mut runtime, _sent) = runtime(folder.path(), &[("probe", "server.lua", script.into())])?;
    let page = Arc::clone(&StartupState::read(&runtime.state).performance);
    StartupState::write(&runtime.state).set_convar(b"sv_performancePage", b"true");
    let (commands, receiver) = mpsc::channel(4);
    let (output, _) = mpsc::channel(1);
    let (_events, mut client_events) = mpsc::channel(1);
    let (_http, http) = mpsc::channel(1);
    let steps = async {
        let send = async |line: &str| {
            let line = CommandRequest::Terminal(line.into());
            commands.send(line).await.expect("a running server");
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        let configured = page.address().expect("a page from the setting");
        send("rustperf page").await;
        assert_eq!(page.address().as_ref(), Some(&configured));
        send("rustperf page off").await;
        assert_eq!(page.address(), None);
        assert!(!crate::scripting::performance::collecting());
        send("rustperf page").await;
        let reopened = page.address().expect("an open page");
        assert_ne!(reopened, configured);
        assert_eq!(reopened.len(), "/rustperf#".len() + 64);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let snapshot = page.snapshot().expect("an open page");
        assert!(snapshot.server.cpu.is_some() && snapshot.server.memory.is_some());
        assert!(snapshot.loops[0].average.is_none() && snapshot.loops[2].average.is_some());
        send("quit").await;
    };
    let run = runtime.run(receiver, output, &mut client_events, http, |_| {});
    tokio::join!(run, steps);
    Ok(())
}

#[test]
#[ignore = "requires NODE_EXECUTABLE pointing to Node with --permission"]
fn node_resources_show_their_own_process() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let script = "on('work', () => { const end = Date.now() + 50; while (Date.now() < end); });";
    let (mut runtime, _sent) = runtime(folder.path(), &[("probe", "server.js", script.into())])?;
    runtime.open_performance_page();
    sample(&mut runtime);
    runtime.registry.events.trigger_empty(b"work")?;
    let snapshot = sample(&mut runtime);
    let probe = row(&snapshot, "probe");
    let usage = probe.process.expect("a Node process");
    assert_eq!(probe.kind, "JavaScript");
    assert!(usage.cpu.unwrap() > 1.0);
    assert!(usage.memory.unwrap() > 1024 * 1024);
    assert_eq!(snapshot.events[0].name.as_deref(), Some("work"));
    Ok(())
}
