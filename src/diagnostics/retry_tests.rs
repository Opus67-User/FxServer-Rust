use std::{env, fs, path::PathBuf, process::Command};

#[test]
fn retry_after_failed_write() -> anyhow::Result<()> {
    const CHILD: &str = "FXSERVER_REPORT_RETRY_CHILD";
    if env::var_os(CHILD).is_some() {
        let directory = PathBuf::from(env::var_os("FXSERVER_CRASH_DIR").unwrap());
        super::report("first", None);
        fs::create_dir(directory)?;
        super::report_once(|| {
            super::report("recursive", None);
            Err(std::io::Error::other("interrupted report"))
        });
        super::report("retry", Some(42));
        super::report("duplicate", None);
        return Ok(());
    }

    let root = tempfile::tempdir()?;
    let directory = root.path().join("reports");
    let output = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "diagnostics::retry_tests::retry_after_failed_write",
        ])
        .env(CHILD, "1")
        .env("FXSERVER_CRASH_DIR", &directory)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let mut reports = fs::read_dir(directory)?;
    let path = reports.next().expect("missing retry report")?.path();
    assert!(reports.next().is_none());
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    assert_eq!(report["event"], "retry");
    assert_eq!(report["source_line"], 42);
    Ok(())
}
