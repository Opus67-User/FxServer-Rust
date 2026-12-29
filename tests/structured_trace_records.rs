use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Instant,
};

#[allow(dead_code)]
#[path = "../src/structured_trace.rs"]
mod trace;

struct CountingAllocator;

static CALLS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        BYTES.fetch_add(size, Relaxed);
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn payload(size: usize) -> Value {
    let item = json!({"values":[null, true, -12, 0.125, "á\0\"\n"], "text":"a".repeat(900)});
    let mut value = json!({"items":vec![item; 512], "padding":""});
    value["padding"] = Value::String("x".repeat(size - serde_json::to_vec(&value).unwrap().len()));
    value
}

fn reference(file: &str, value: &Value) -> Vec<u8> {
    let data = json!({"type":"script_structured_trace","payload":value,"resource":"test"});
    serde_json::to_vec(&json!({
        "channel":"citizen-server-impl","func":"script_event","file":file,"line":77,"data":data
    }))
    .unwrap()
}

#[test]
fn nested_trace_records() {
    let receiver = trace::capture();
    trace::nucleus_connected("https://example.invalid/");
    let record = receiver.try_recv().unwrap();
    let parsed: Value = serde_json::from_slice(&record).unwrap();
    let file = parsed["file"].as_str().unwrap();
    assert!(file.ends_with("structured_trace.rs"));
    assert_eq!(
        record,
        serde_json::to_vec(&json!({
            "channel":"citizen-server-impl","func":"nucleus_connected","file":file,"line":91,
            "data":{"type":"nucleus_connected","url":"https://example.invalid/"}
        }))
        .unwrap()
    );
    trace::script_log("test", b"\xff");
    trace::script_log("test", "á line\n".as_bytes());
    let record: Value = serde_json::from_slice(&receiver.try_recv().unwrap()).unwrap();
    let line = json!({"type":"script_log","resource":"test","text":"á line\n"});
    assert_eq!(record["data"], line);
    let size = 500 * 1024;
    let value = payload(size);
    assert_eq!(serde_json::to_vec(&value).unwrap().len(), size);
    let expected = reference(file, &value);
    let limit = 1024 * 1024;
    for bytes in [limit - 1, limit, limit + 1] {
        let input = payload(bytes - (expected.len() - size));
        let encoded = reference(file, &input);
        assert_eq!(encoded.len(), bytes);
        trace::script_event("test", input);
        if bytes <= limit {
            assert_eq!(receiver.try_recv().unwrap(), encoded);
        } else {
            assert!(matches!(
                receiver.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            ));
        }
    }
    for _ in 0..if cfg!(debug_assertions) { 1 } else { 5 } {
        let mut elapsed = std::time::Duration::ZERO;
        let mut calls = 0;
        let mut bytes = 0;
        let iterations = if cfg!(debug_assertions) { 1 } else { 100 };
        for _ in 0..iterations {
            let input = value.clone();
            let start = Instant::now();
            let before = (CALLS.load(Relaxed), BYTES.load(Relaxed));
            trace::script_event("test", input);
            calls += CALLS.load(Relaxed) - before.0;
            bytes += BYTES.load(Relaxed) - before.1;
            elapsed += start.elapsed();
            assert_eq!(receiver.try_recv().unwrap(), expected);
        }
        println!(
            "{} ns/event, {} allocation calls/event, {} requested bytes/event",
            elapsed.as_nanos() / iterations as u128,
            calls / iterations,
            bytes / iterations
        );
    }
}
