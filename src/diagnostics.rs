use std::{
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

static REPORTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install() {
    if std::env::var_os("FXSERVER_CRASH_DIR").is_none() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report("panic", info.location().map(|loc| loc.line()));
        previous(info);
    }));
}

pub(crate) fn report(reason: &str, line: Option<u32>) {
    let Some(directory) = std::env::var_os("FXSERVER_CRASH_DIR") else {
        return;
    };
    report_once(|| write_report(Path::new(&directory), reason, line));
}

fn report_once(write: impl FnOnce() -> std::io::Result<()>) {
    if !REPORTED.swap(true, Ordering::Relaxed) && write().is_err() {
        REPORTED.store(false, Ordering::Relaxed);
    }
}

fn write_report(directory: &Path, reason: &str, line: Option<u32>) -> std::io::Result<()> {
    let report = serde_json::json!({
        "event":reason,"source_line":line,
        "uptime_ms":crate::SERVER_START.elapsed().as_millis(),
        "pid":std::process::id(),
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH
    });
    let mut file = tempfile::Builder::new()
        .prefix("fxserver-")
        .suffix(".json")
        .tempfile_in(directory)?;
    writeln!(file, "{report}")?;
    file.keep()?;
    Ok(())
}

#[cfg(test)]
mod retry_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn report_contains_only_diagnostic_fields() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        super::write_report(dir.path(), "panic", Some(42))?;
        let path = std::fs::read_dir(dir.path())?.next().unwrap()?.path();
        let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        assert_eq!(data["source_line"], 42);
        assert_eq!(data.as_object().unwrap().len(), 6);
        Ok(())
    }
}
