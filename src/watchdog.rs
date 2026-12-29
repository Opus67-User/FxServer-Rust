use std::{
    cell::RefCell,
    future::{Future, poll_fn},
    io::{self, Write},
    pin::pin,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use crate::config::WatchdogSettings;

const EXIT_STALLED: i32 = 70;
const STDERR_GRACE: Duration = Duration::from_millis(25);

struct Report {
    message: String,
    flushed: Option<mpsc::Sender<()>>,
}

static OUTPUT: LazyLock<Option<mpsc::SyncSender<Report>>> = LazyLock::new(|| {
    let (sender, receiver) = mpsc::sync_channel::<Report>(4);
    thread::Builder::new()
        .name("watchdog-stderr".into())
        .spawn(move || {
            for report in receiver {
                let mut error = io::stderr().lock();
                let _ = error.write_all(report.message.as_bytes());
                let _ = error.flush();
                if let Some(flushed) = report.flushed {
                    let _ = flushed.send(());
                }
            }
        })
        .ok()?;
    Some(sender)
});

#[derive(Clone, Copy)]
pub(crate) enum Lane {
    Main,
    Network,
}

#[derive(Clone)]
pub(crate) struct Active {
    lanes: Arc<Mutex<Lanes>>,
    lane: Lane,
}

type Lanes = [Option<Activity>; 2];

struct Activity {
    started: Instant,
    warned: bool,
    label: Option<Label>,
}

#[derive(Clone)]
enum Label {
    Sync,
    Resource { resource: String, callback: String },
    Tick(Arc<str>),
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

pub(crate) struct Monitor {
    lanes: Arc<Mutex<Lanes>>,
    stop: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub(crate) fn start(settings: WatchdogSettings) -> Result<Self> {
        let lanes = Arc::new(Mutex::new([None, None]));
        let (stop, receiver) = mpsc::channel();
        let watched = Arc::clone(&lanes);
        let warn_after = Duration::from_millis(settings.warn_after_ms.into());
        let shutdown_after = (settings.shutdown_after_ms > 0)
            .then(|| Duration::from_millis(settings.shutdown_after_ms.into()));
        let interval = (warn_after / 4).clamp(Duration::from_millis(1), Duration::from_secs(1));
        let thread = thread::Builder::new()
            .name("server-watchdog".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = receiver.recv_timeout(interval) {
                    for (index, default_loop) in ["svMain", "svNetwork"].into_iter().enumerate() {
                        let stall = {
                            let mut lanes = lock(&watched);
                            lanes[index].as_mut().and_then(|activity| {
                                let elapsed = activity.started.elapsed();
                                let fatal = shutdown_after.is_some_and(|limit| elapsed >= limit);
                                let warn = !activity.warned && elapsed >= warn_after;
                                if warn || fatal {
                                    activity.warned = true;
                                    Some((elapsed, activity.label.clone(), warn, fatal))
                                } else {
                                    None
                                }
                            })
                        };
                        if let Some((elapsed, label, warn, fatal)) = stall {
                            if warn {
                                report(default_loop, elapsed, label.as_ref(), false);
                            }
                            if fatal {
                                report(default_loop, elapsed, label.as_ref(), true);
                            }
                        }
                    }
                }
            })
            .context("cannot start server watchdog thread")?;
        Ok(Self {
            lanes,
            stop,
            thread: Some(thread),
        })
    }

    pub(crate) fn run<T>(&self, lane: Lane, work: impl FnOnce() -> T) -> T {
        let active = Active {
            lanes: Arc::clone(&self.lanes),
            lane,
        };
        lock(&self.lanes)[lane as usize] = Some(Activity {
            started: Instant::now(),
            warned: false,
            label: None,
        });
        let previous = ACTIVE.replace(Some(active));
        let _poll = ActivePoll {
            monitor: self,
            lane,
            previous,
        };
        work()
    }

    pub(crate) async fn watch<F: Future>(&self, lane: Lane, future: F) -> F::Output {
        let mut future = pin!(future);
        poll_fn(|context| self.run(lane, || future.as_mut().poll(context))).await
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct ActivePoll<'a> {
    monitor: &'a Monitor,
    lane: Lane,
    previous: Option<Active>,
}

impl Drop for ActivePoll<'_> {
    fn drop(&mut self) {
        ACTIVE.replace(self.previous.take());
        lock(&self.monitor.lanes)[self.lane as usize] = None;
    }
}

pub(crate) struct Scope {
    active: Active,
    previous: Option<Label>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(activity) = lock(&self.active.lanes)[self.active.lane as usize].as_mut() {
            activity.label = self.previous.take();
        }
    }
}

pub(crate) fn resource(resource: &str, callback: impl FnOnce() -> String) -> Option<Scope> {
    label(|| Label::Resource {
        resource: resource.to_owned(),
        callback: callback(),
    })
}

pub(crate) fn tick(resource: &Arc<str>) -> Option<Scope> {
    label(|| Label::Tick(Arc::clone(resource)))
}

pub(crate) fn current() -> Option<Active> {
    ACTIVE.with_borrow(Option::clone)
}

pub(crate) fn adopt(active: Option<Active>) {
    ACTIVE.set(active);
}

pub(crate) fn check_in() {
    ACTIVE.with_borrow(|slot| {
        if let Some(active) = slot
            && let Some(activity) = lock(&active.lanes)[active.lane as usize].as_mut()
        {
            activity.started = Instant::now();
            activity.warned = false;
        }
    });
}

pub(crate) fn sync() -> Option<Scope> {
    label(|| Label::Sync)
}

fn label(build: impl FnOnce() -> Label) -> Option<Scope> {
    ACTIVE.with_borrow(|slot| {
        let active = slot.as_ref()?;
        let label = build();
        let mut lanes = lock(&active.lanes);
        let previous = lanes[active.lane as usize].as_mut()?.label.replace(label);
        Some(Scope {
            active: active.clone(),
            previous,
        })
    })
}

fn lock(lanes: &Mutex<Lanes>) -> MutexGuard<'_, Lanes> {
    lanes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) struct Hitch {
    thread: &'static str,
    limit: Duration,
    last: Instant,
}

impl Hitch {
    pub(crate) fn new(thread: &'static str) -> Self {
        Self {
            thread,
            limit: Duration::from_millis(150),
            last: Instant::now(),
        }
    }

    pub(crate) fn tick(&mut self, now: Instant) -> Option<String> {
        let interval = now.duration_since(std::mem::replace(&mut self.last, now));
        if interval <= self.limit {
            return None;
        }
        crate::structured_trace::hitch(self.thread, interval);
        let name = if self.thread == "svMain" {
            "server"
        } else {
            "network"
        };
        Some(format!(
            "{name} thread hitch warning: timer interval of {} milliseconds\n",
            interval.as_millis()
        ))
    }
}

fn report(default_loop: &str, elapsed: Duration, label: Option<&Label>, fatal: bool) {
    let (loop_name, context) = match label {
        Some(Label::Tick(resource)) => (
            default_loop,
            format!("resource {resource:?}, callback \"tick\""),
        ),
        Some(Label::Sync) => ("svSync", "OneSync replication".to_owned()),
        Some(Label::Resource { resource, callback }) => (
            default_loop,
            format!("resource {resource:?}, callback {callback:?}"),
        ),
        None => (default_loop, "server loop work".to_owned()),
    };
    if fatal {
        crate::structured_trace::watchdog_bite(loop_name);
    } else {
        let stack = label.map_or_else(|| "root".to_owned(), |_| format!("{context} <- root"));
        crate::structured_trace::watchdog_bark(loop_name, elapsed, &stack);
    }
    let action = if fatal {
        "terminating process"
    } else {
        "warning"
    };
    let message = format!(
        "Watchdog {action}: {loop_name} stalled for {} ms ({context})\n",
        elapsed.as_millis()
    );
    let (flushed, completion) = mpsc::channel();
    if let Some(output) = OUTPUT.as_ref() {
        let _ = output.try_send(Report {
            message,
            flushed: fatal.then_some(flushed),
        });
    }
    if fatal {
        crate::diagnostics::report(loop_name, None);
        let _ = completion.recv_timeout(STDERR_GRACE);
        crate::structured_trace::shutdown();
        std::process::exit(EXIT_STALLED);
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process::Command};

    use super::*;

    #[test]
    fn stalled_tick_restores_outer_resource_after_nested_callback() -> Result<()> {
        const CHILD: &str = "FXSERVER_RUST_WATCHDOG_TICK_CHILD";
        const TEST: &str =
            "watchdog::tests::stalled_tick_restores_outer_resource_after_nested_callback";
        if let Ok(mode) = env::var(CHILD) {
            let monitor = Monitor::start(WatchdogSettings {
                warn_after_ms: 20,
                shutdown_after_ms: 200,
            })?;
            let name: Arc<str> = "outer\n\"é".into();
            monitor.run(Lane::Main, || {
                let _tick = if mode == "shared" {
                    tick(&name)
                } else {
                    resource(&name, || "tick".into())
                }
                .unwrap();
                drop(resource("inner", || "event:test".into()).unwrap());
                check_in();
                thread::sleep(Duration::from_secs(5));
            });
            anyhow::bail!("watchdog did not terminate the test process");
        }
        for mode in ["owned", "shared"] {
            let output = Command::new(env::current_exe()?)
                .args(["--exact", TEST])
                .env(CHILD, mode)
                .output()?;
            let stderr = String::from_utf8(output.stderr)?;
            assert_eq!(output.status.code(), Some(EXIT_STALLED), "{stderr}");
            let mut lines = stderr.lines();
            for action in ["warning", "terminating process"] {
                let line = lines.next().unwrap();
                let elapsed = line
                    .strip_prefix(&format!("Watchdog {action}: svMain stalled for "))
                    .and_then(|s| s.strip_suffix(r#" ms (resource "outer\n\"é", callback "tick")"#))
                    .unwrap_or_else(|| panic!("{stderr}"));
                assert!(elapsed.parse::<u128>()? >= 20);
            }
            assert_eq!(lines.next(), None);
        }
        Ok(())
    }

    #[test]
    fn hitches_are_reported_only_above_the_stock_limit() {
        let mut hitch = Hitch::new("svMain");
        let start = hitch.last;
        assert_eq!(hitch.tick(start + Duration::from_millis(150)), None);
        assert_eq!(
            hitch.tick(start + Duration::from_millis(301)).as_deref(),
            Some("server thread hitch warning: timer interval of 151 milliseconds\n")
        );
        assert_eq!(hitch.tick(start + Duration::from_millis(350)), None);
    }

    #[test]
    fn reports_network_and_sync_watchdog_diagnostics() -> Result<()> {
        const CHILD: &str = "FXSERVER_RUST_WATCHDOG_LANE_TEST_CHILD";
        const TEST: &str = "watchdog::tests::reports_network_and_sync_watchdog_diagnostics";

        if env::var_os(CHILD).is_some() {
            let monitor = Monitor::start(WatchdogSettings {
                warn_after_ms: 20,
                shutdown_after_ms: 0,
            })?;
            monitor.run(Lane::Network, || {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !lock(&monitor.lanes)[Lane::Network as usize]
                    .as_ref()
                    .unwrap()
                    .warned
                {
                    assert!(Instant::now() < deadline, "network warning did not fire");
                    thread::sleep(Duration::from_millis(5));
                }
            });
            drop(monitor);

            let monitor = Monitor::start(WatchdogSettings {
                warn_after_ms: 20,
                shutdown_after_ms: 200,
            })?;
            monitor.run(Lane::Network, || {
                let _scope = sync().unwrap();
                thread::sleep(Duration::from_secs(5));
            });
            anyhow::bail!("watchdog did not terminate the test process");
        }

        let output = Command::new(env::current_exe()?)
            .args(["--exact", TEST])
            .env(CHILD, "1")
            .output()?;
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(output.status.code(), Some(EXIT_STALLED), "{stderr}");
        let records = stderr.lines().collect::<Vec<_>>();
        assert_eq!(records.len(), 3, "{stderr}");
        assert!(records[0].starts_with("Watchdog warning: svNetwork stalled"));
        assert!(records[0].ends_with("(server loop work)"));
        assert!(records[1].starts_with("Watchdog warning: svSync stalled"));
        assert!(records[2].starts_with("Watchdog terminating process: svSync stalled"));
        assert!(
            records[1..]
                .iter()
                .all(|record| record.ends_with("(OneSync replication)"))
        );
        Ok(())
    }
}
