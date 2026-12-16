use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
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
mod watchdog {
    include!("../src/watchdog.rs");

    use super::{COUNTS, black_box};

    #[test]
    #[ignore = "release allocation and timing probe"]
    fn profile_ticks() -> Result<()> {
        let monitor = Monitor::start(WatchdogSettings {
            warn_after_ms: 60_000,
            shutdown_after_ms: 0,
        })?;
        let names: Vec<Arc<str>> = (0..256)
            .map(|i| format!("resource_{i:03}").into())
            .collect();
        let shared = std::env::var("WATCHDOG_LABEL_MODE").as_deref() == Ok("shared");
        let run = |rounds| {
            for _ in 0..rounds {
                for name in &names {
                    let scope = if shared {
                        label(|| Label::Tick(Arc::clone(name)))
                    } else {
                        resource(name, || "tick".into())
                    };
                    drop(black_box(scope.unwrap()));
                }
            }
        };
        monitor.run(Lane::Main, || {
            run(32);
            COUNTS.set(Some((0, 0)));
            run(4096);
            let counts = COUNTS.replace(None).unwrap();
            assert_eq!(
                counts,
                if shared {
                    (0, 0)
                } else {
                    (2_097_152, 16_777_216)
                }
            );
            let start = Instant::now();
            run(32768);
            println!(
                "shared={shared} allocations={} bytes={} elapsed_ms={:.3}",
                counts.0,
                counts.1,
                start.elapsed().as_secs_f64() * 1000.
            );
        });
        Ok(())
    }
}
