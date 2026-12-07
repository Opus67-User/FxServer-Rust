use std::{
    fs::File,
    io::{self, Write},
    sync::{
        OnceLock,
        mpsc::{SyncSender, sync_channel},
    },
    thread,
};

use serde_json::{Value, json};

const QUEUE_CAPACITY: usize = 32;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
static OUTPUT: OnceLock<SyncSender<Vec<u8>>> = OnceLock::new();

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
        })?;
    let _ = OUTPUT.set(sender);
    Ok(())
}

pub(crate) fn script_event(resource: &str, payload: Value) {
    let Some(output) = OUTPUT.get() else {
        return;
    };
    let record = json!({
        "channel": "citizen-server-impl",
        "func": "script_event",
        "file": file!(),
        "line": line!(),
        "data": {
            "type": "script_structured_trace",
            "payload": payload,
            "resource": resource,
        },
    });
    if let Ok(bytes) = serde_json::to_vec(&record)
        && bytes.len() <= MAX_RECORD_BYTES
    {
        let _ = output.try_send(bytes);
    }
}
