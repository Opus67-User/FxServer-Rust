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

use serde_json::{Value, json};

const QUEUE_CAPACITY: usize = 32;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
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
            json!({
                "type": "script_structured_trace",
                "payload": payload,
                "resource": resource,
            }),
        );
    }
}

pub(crate) fn nucleus_connected(url: &str) {
    if let Some(output) = OUTPUT.get() {
        emit(
            output,
            "nucleus_connected",
            json!({
                "type": "nucleus_connected",
                "url": url,
            }),
        );
    }
}

#[track_caller]
fn emit(output: &Mutex<Option<Output>>, function: &str, data: Value) {
    let source = std::panic::Location::caller();
    let record = json!({
        "channel": "citizen-server-impl",
        "func": function,
        "file": source.file(),
        "line": source.line(),
        "data": data,
    });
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
