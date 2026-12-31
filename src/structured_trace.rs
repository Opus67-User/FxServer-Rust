use std::{
    fs::File,
    io::{self, Write},
    sync::{
        Mutex, OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

use serde_json::Value;

const QUEUE_CAPACITY: usize = 1024;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
const MAX_LOG_BYTES: usize = 64 * 1024;
static OUTPUT: OnceLock<Mutex<Option<Output>>> = OnceLock::new();

#[derive(Debug)]
struct Output {
    sender: SyncSender<Vec<u8>>,
    finished: Receiver<()>,
}

pub(crate) fn shutdown() {
    if let Some(output) = OUTPUT.get() {
        let pending = output.lock().unwrap().take();
        if let Some(Output { sender, finished }) = pending {
            drop(sender);
            let _ = finished.recv_timeout(Duration::from_millis(200));
        }
    }
}

unsafe extern "C" {
    fn fxserver_duplicate_trace_descriptor() -> isize;
}

pub(crate) fn init() -> io::Result<()> {
    let descriptor = unsafe { fxserver_duplicate_trace_descriptor() };
    if descriptor == -1 {
        return Ok(());
    }

    #[cfg(windows)]
    let file = {
        use std::os::windows::io::FromRawHandle;
        unsafe { File::from_raw_handle(descriptor as _) }
    };
    #[cfg(unix)]
    let file = {
        use std::os::fd::FromRawFd;
        unsafe { File::from_raw_fd(descriptor as _) }
    };

    let (sender, receiver) = sync_channel::<Vec<u8>>(QUEUE_CAPACITY);
    let (done, finished) = sync_channel(1);
    thread::Builder::new()
        .name("structured-trace".to_owned())
        .spawn(move || {
            let mut file = file;
            if file.write_all(br#"{"test":"test"}"#).is_ok() {
                for record in receiver {
                    if file.write_all(&record).is_err() {
                        break;
                    }
                }
            }
            let _ = done.send(());
        })?;
    let _ = OUTPUT.set(Mutex::new(Some(Output { sender, finished })));
    Ok(())
}

pub(crate) fn script_event(resource: &str, payload: Value) {
    if let Some(output) = OUTPUT.get() {
        emit(
            output,
            "script_event",
            ScriptEvent {
                payload: &payload,
                resource,
                r#type: "script_structured_trace",
            },
        );
    }
}

pub(crate) fn nucleus_connected(url: &str) {
    if let Some(output) = OUTPUT.get() {
        emit(
            output,
            "nucleus_connected",
            NucleusConnected {
                r#type: "nucleus_connected",
                url,
            },
        );
    }
}

pub(crate) fn hitch(thread: &str, time: Duration) {
    record(serde_json::json!({
        "type": "hitch",
        "thread": thread,
        "time": time.as_millis() as u64,
    }));
}

pub(crate) fn bind_error(address: std::net::SocketAddr) {
    record(serde_json::json!({
        "type": "bind_error",
        "address": address.to_string(),
    }));
}

pub(crate) fn watchdog_bark(thread: &str, time: Duration, stack: &str) {
    record(serde_json::json!({
        "type": "watchdog_bark",
        "thread": thread,
        "time": time.as_millis() as u64,
        "stack": stack,
    }));
}

pub(crate) fn watchdog_bite(thread: &str) {
    record(serde_json::json!({
        "type": "watchdog_bite",
        "thread": thread,
    }));
}

pub(crate) fn large_event_warning(name: &[u8], size: usize) {
    record(serde_json::json!({
        "type": "large_event_warning",
        "event_type": "regular",
        "event_name": String::from_utf8_lossy(name),
        "event_size": size,
    }));
}

pub(crate) fn script_log(resource: &str, text: &[u8]) {
    if let Some(output) = OUTPUT.get()
        && text.len() <= MAX_LOG_BYTES
        && let Ok(text) = std::str::from_utf8(text)
    {
        emit(
            output,
            "ScriptTrace",
            ScriptLog {
                resource,
                text,
                r#type: "script_log",
            },
        );
    }
}

pub(crate) fn record(data: Value) {
    if let Some(output) = OUTPUT.get() {
        emit(output, "record", data);
    }
}

#[derive(serde::Serialize)]
struct ScriptEvent<'a> {
    payload: &'a Value,
    resource: &'a str,
    r#type: &'static str,
}

#[derive(serde::Serialize)]
struct ScriptLog<'a> {
    resource: &'a str,
    text: &'a str,
    r#type: &'static str,
}

#[derive(serde::Serialize)]
struct NucleusConnected<'a> {
    r#type: &'static str,
    url: &'a str,
}

#[derive(serde::Serialize)]
struct Record<'a, T> {
    channel: &'static str,
    data: T,
    file: &'static str,
    func: &'a str,
    line: u32,
}

#[track_caller]
fn emit(output: &Mutex<Option<Output>>, function: &str, data: impl serde::Serialize) {
    let source = std::panic::Location::caller();
    let record = Record {
        channel: "citizen-server-impl",
        data,
        file: source.file(),
        func: function,
        line: source.line(),
    };
    if let Ok(bytes) = serde_json::to_vec(&record)
        && bytes.len() <= MAX_RECORD_BYTES
        && let Some(output) = output.lock().unwrap().as_ref()
    {
        let _ = output.sender.try_send(bytes);
    }
}

#[cfg(test)]
pub(crate) fn capture() -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
    OUTPUT
        .set(Mutex::new(Some(Output {
            sender,
            finished: sync_channel(1).1,
        })))
        .expect("only one process-wide trace listener");
    receiver
}
