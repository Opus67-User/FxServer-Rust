use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use super::ScriptRuntime;
use crate::{
    config::{StartupState, console_bool},
    performance::{LoopRow, Page, ProcessRow, Snapshot, Usage},
    scripting::performance::{self as collector, milliseconds, per_second},
};

const INTERVAL: Duration = Duration::from_secs(1);

unsafe extern "C" {
    fn fxserver_process_usage(id: u32, cpu_ns: *mut u64, memory: *mut u64) -> i32;
}

pub(super) struct Report {
    page: Arc<Page>,
    started: Instant,
    pub(super) sampled: Instant,
    processes: HashMap<u32, u64>,
    hitches: u64,
    last_hitch: Option<String>,
}

impl Report {
    fn usage(&self, id: u32, seconds: f64, seen: &mut HashMap<u32, u64>) -> Usage {
        let (mut cpu, mut memory) = (0, 0);
        if unsafe { fxserver_process_usage(id, &mut cpu, &mut memory) } == 0 {
            return Usage::default();
        }
        seen.insert(id, cpu);
        let used = self
            .processes
            .get(&id)
            .map(|before| cpu.saturating_sub(*before));
        Usage {
            cpu: used.map(|used| milliseconds(per_second(used, seconds) as u64)),
            memory: Some(memory),
        }
    }
}

impl ScriptRuntime {
    pub(super) fn open_configured_performance_page(&mut self) {
        let wanted = StartupState::read(&self.state)
            .convar(b"sv_performancepage")
            .is_some_and(|value| console_bool(&String::from_utf8_lossy(value)));
        if wanted {
            self.open_performance_page();
        }
    }

    pub(super) fn open_performance_page(&mut self) {
        let (page, port) = {
            let state = StartupState::read(&self.state);
            (Arc::clone(&state.performance), state.primary_tcp_port)
        };
        if self.report.is_none() {
            if let Err(error) = page.open() {
                crate::console::error!("Could not create the performance page link: {error}");
                return;
            }
            collector::start();
            StartupState::read(&self.state).metrics.take_loops();
            let now = Instant::now();
            self.report = Some(Report {
                page: Arc::clone(&page),
                started: now,
                sampled: now,
                processes: HashMap::new(),
                hitches: 0,
                last_hitch: None,
            });
            self.publish_performance(now);
        }
        if let Some(address) = page.address() {
            crate::console::info!(
                "Performance page: http://127.0.0.1:{}{address}",
                port.unwrap_or(30120)
            );
            crate::console::info!(
                "The server address works too. Keep the link secret | rustperf page off to stop"
            );
        }
    }

    pub(super) fn close_performance_page(&mut self) {
        if let Some(report) = self.report.take() {
            report.page.close();
            collector::stop();
        }
        crate::console::info!("The performance page is off");
    }

    pub(super) fn record_hitch(&mut self, warning: &str) {
        if let Some(report) = &mut self.report {
            report.hitches += 1;
            report.last_hitch = Some(warning.trim_end().to_owned());
        }
    }

    pub(super) fn update_performance_page(&mut self) {
        let now = Instant::now();
        if self
            .report
            .as_ref()
            .is_some_and(|report| now.duration_since(report.sampled) >= INTERVAL)
        {
            self.publish_performance(now);
        }
    }

    pub(super) fn publish_performance(&mut self, now: Instant) {
        let Some(report) = &mut self.report else {
            return;
        };
        let seconds = now
            .duration_since(std::mem::replace(&mut report.sampled, now))
            .as_secs_f64()
            .max(0.001);
        let mut processes = HashMap::new();
        let resources = self.lifecycle.resources.borrow();
        let running: HashSet<_> = resources
            .iter()
            .map(|resource| resource.name.as_ref())
            .collect();
        collector::forget_stopped(&running);
        let hosts = [
            ("C#", &self.registry.csharp),
            ("Protected scripts", &self.registry.protected),
        ];
        let mut shared = hosts.map(|(name, _)| (name, Vec::new()));
        let mut rows = Vec::new();
        let mut javascript = HashMap::new();
        for resource in resources.iter() {
            let Some(lua) = &resource.lua else {
                continue;
            };
            let mut row = collector::resource_row(&resource.name, seconds);
            row.memory = lua.used_memory() as u64;
            row.kind = "Lua";
            if let Some(node) = resource.node.borrow().as_ref() {
                row.kind = "JavaScript";
                if node.shares_process() {
                    let names = javascript.entry(node.process()).or_insert_with(Vec::new);
                    names.push(row.name.clone());
                } else {
                    row.process = Some(report.usage(node.process(), seconds, &mut processes));
                }
            }
            for ((_, host), (kind, names)) in hosts.iter().zip(&mut shared) {
                if host.lua(&resource.name).is_some() {
                    row.kind = *kind;
                    names.push(row.name.clone());
                }
            }
            rows.push(row);
        }
        let javascript = javascript.into_iter().map(|(id, resources)| ProcessRow {
            name: "JavaScript",
            resources,
            usage: report.usage(id, seconds, &mut processes),
        });
        let mut processes_shared: Vec<_> = javascript.collect();
        processes_shared.extend(hosts.iter().zip(shared).filter_map(
            |((_, host), (name, resources))| {
                let id = host.process()?;
                Some(ProcessRow {
                    name,
                    resources,
                    usage: report.usage(id, seconds, &mut processes),
                })
            },
        ));
        let loops = StartupState::read(&self.state).metrics.take_loops().map(
            |(name, count, total, longest)| LoopRow {
                name,
                average: (count != 0).then(|| milliseconds((total * 1e9 / count as f64) as u64)),
                longest: (count != 0).then(|| milliseconds(longest.as_nanos() as u64)),
            },
        );
        let players = self.registry.admin.network_sample().0;
        collector::set_players(players);
        let snapshot = Snapshot {
            uptime_seconds: crate::SERVER_START.elapsed().as_secs(),
            measured_seconds: now.duration_since(report.started).as_secs(),
            players,
            server: report.usage(std::process::id(), seconds, &mut processes),
            loops: loops.into(),
            hitches: report.hitches,
            last_hitch: report.last_hitch.clone(),
            resources: rows,
            processes: processes_shared,
            events: collector::event_rows(seconds),
        };
        report.processes = processes;
        report.page.publish(snapshot);
    }
}
