use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

mod config {
    pub struct WatchdogSettings {
        pub warn_after_ms: u32,
        pub shutdown_after_ms: u32,
    }
}

mod diagnostics {
    pub fn report(_: &str, _: Option<&str>) {}
}

mod console {
    pub mod output {
        pub enum Stream {
            Error,
        }

        pub fn write(_: Stream, text: &[u8]) -> std::io::Result<()> {
            std::io::Write::write_all(&mut std::io::stderr(), text)
        }

        pub fn flush(_: std::time::Duration) {}
    }
}

struct CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

thread_local! {
    static COUNTS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if let Some((calls, bytes)) = COUNTS.get() {
            COUNTS.set(Some((calls + 1, bytes + layout.size())));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[allow(dead_code)]
#[path = "../src/structured_trace.rs"]
mod structured_trace;

#[allow(dead_code)]
mod watchdog {
    include!("../src/watchdog.rs");
}
