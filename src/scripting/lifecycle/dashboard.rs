use std::{cmp::Reverse, time::Instant};

use super::ScriptRuntime;

unsafe extern "C" {
    fn fxserver_thread_cpu_ns() -> u64;
}

pub(in crate::scripting) fn cpu_ns() -> u64 {
    unsafe { fxserver_thread_cpu_ns() }
}

#[derive(Default, Clone, Copy)]
pub(in crate::scripting) struct Sample {
    pub(super) ticks: u64,
    pub(super) cpu: u64,
    pub(super) peak_us: u128,
}

impl ScriptRuntime {
    pub(super) fn dashboard(&self) {
        let now = Instant::now();
        let elapsed = self
            .lifecycle
            .monitor
            .replace(self.lifecycle.monitor.get().map(|_| now))
            .map(|start| now.duration_since(start).as_secs_f64());
        let mut rows = Vec::new();
        for resource in self.lifecycle.resources.borrow().iter() {
            if let Some(lua) = &resource.lua {
                let sample = resource.sample.take();
                rows.push((sample, lua.used_memory(), resource.name.clone()));
            }
        }
        rows.sort_unstable_by_key(|(sample, bytes, _)| {
            Reverse((sample.cpu, sample.peak_us, *bytes))
        });
        let (players, mut ping) = self.registry.admin.network_sample();
        ping.sort_unstable();
        let pct = |n: usize| {
            ping.get(ping.len() * n / 100)
                .map_or_else(|| "-".into(), i32::to_string)
        };
        crate::console::info!(
            "FXSERVER-RUST | {} players | ping p50/p95 {}/{} ms | {} Lua resources | {:.1} MiB Lua heap",
            players,
            pct(50),
            pct(95),
            rows.len(),
            rows.iter().map(|r| r.1).sum::<usize>() as f64 / 1048576.
        );
        if let Some(seconds) = elapsed {
            crate::console::info!(
                "Scheduled Lua work over {seconds:.2}s | CPU % of one core | peak tick ms | heap MiB | ticks | resource"
            );
        } else {
            crate::console::info!(
                "Lua heap snapshot | use rustperf on for scheduled CPU and peak tick times"
            );
        }
        for (sample, bytes, name) in rows.into_iter().take(15) {
            let heap = bytes as f64 / 1048576.;
            if let Some(seconds) = elapsed {
                let cpu = sample.cpu as f64 / 1e7 / seconds.max(0.000001);
                crate::console::info!(
                    "{cpu:7.2}%  {:9.3} ms  {heap:8.2} MiB  {:7}  {name:?}",
                    sample.peak_us as f64 / 1000.,
                    sample.ticks
                );
            } else {
                crate::console::info!("{heap:8.2} MiB  {name:?}");
            }
        }
    }
}
