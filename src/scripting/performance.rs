use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Instant,
};

use super::lifecycle::dashboard::cpu_ns;
use crate::performance::{EventRow, ResourceRow};

const MAX_EVENTS: usize = 1000;
const MAX_NAME: usize = 128;

thread_local! {
    static COLLECTING: Cell<bool> = const { Cell::new(false) };
    static COLLECTOR: RefCell<Option<Collector>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Default)]
struct Time {
    cpu: u64,
    wall: u64,
}

impl Time {
    fn add(&mut self, other: Self) {
        self.cpu += other.cpu;
        self.wall += other.wall;
    }
}

#[derive(Clone, Copy, Default)]
struct Totals {
    cpu: u64,
    calls: u64,
    received: u64,
    received_bytes: u64,
    sent: u64,
    sent_bytes: u64,
}

#[derive(Default)]
struct ResourceUse {
    total: Totals,
    shown: Totals,
    longest: u64,
}

#[derive(Default)]
struct EventUse {
    name: Option<String>,
    total: Totals,
    shown: Totals,
    longest: u64,
    resources: HashMap<Rc<str>, u64>,
}

struct Frame {
    resource: Rc<str>,
    event: Option<usize>,
    used: Time,
}

struct ActiveEvent {
    id: usize,
    used: Time,
}

struct Collector {
    started: Instant,
    last: Time,
    players: u64,
    frames: Vec<Frame>,
    active: Vec<ActiveEvent>,
    resources: HashMap<Rc<str>, ResourceUse>,
    names: HashMap<Box<[u8]>, usize>,
    events: Vec<EventUse>,
}

impl Collector {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            last: Time::default(),
            players: 0,
            frames: Vec::new(),
            active: Vec::new(),
            resources: HashMap::new(),
            names: HashMap::new(),
            events: vec![EventUse::default()],
        }
    }

    fn charge(&mut self) {
        let now = Time {
            cpu: cpu_ns(),
            wall: self.started.elapsed().as_nanos() as u64,
        };
        let last = std::mem::replace(&mut self.last, now);
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let used = Time {
            cpu: now.cpu.saturating_sub(last.cpu),
            wall: now.wall.saturating_sub(last.wall),
        };
        frame.used.add(used);
        if let Some(event) = frame.event {
            self.active[event].used.add(used);
        }
    }

    fn resource(&mut self, name: &Rc<str>) -> &mut ResourceUse {
        if !self.resources.contains_key(name) {
            self.resources
                .insert(Rc::clone(name), ResourceUse::default());
        }
        self.resources.get_mut(name).expect("measured resource")
    }

    fn event(&mut self, name: &[u8]) -> usize {
        let key = &name[..name.len().min(MAX_NAME)];
        if let Some(&id) = self.names.get(key) {
            return id;
        }
        if self.names.len() == MAX_EVENTS {
            return 0;
        }
        let id = self.events.len();
        let mut text = String::from_utf8_lossy(key).into_owned();
        if key.len() < name.len() {
            text.push('…');
        }
        self.names.insert(key.into(), id);
        self.events.push(EventUse {
            name: Some(text),
            ..EventUse::default()
        });
        id
    }

    fn leave(&mut self) {
        self.charge();
        let Some(frame) = self.frames.pop() else {
            return;
        };
        let resource = self.resource(&frame.resource);
        resource.total.cpu += frame.used.cpu;
        resource.longest = resource.longest.max(frame.used.wall);
        if let Some(event) = frame.event {
            let id = self.active[event].id;
            *self.events[id].resources.entry(frame.resource).or_default() += frame.used.cpu;
        }
    }

    fn finish_event(&mut self) {
        if let Some(active) = self.active.pop() {
            let event = &mut self.events[active.id];
            event.total.cpu += active.used.cpu;
            event.total.calls += 1;
            event.longest = event.longest.max(active.used.wall);
        }
    }
}

fn collect(action: impl FnOnce(&mut Collector)) {
    if collecting() {
        COLLECTOR.with_borrow_mut(|collector| collector.as_mut().map(action));
    }
}

pub(super) fn collecting() -> bool {
    COLLECTING.get()
}

pub(super) fn start() {
    COLLECTOR.set(Some(Collector::new()));
    COLLECTING.set(true);
}

pub(super) fn stop() {
    COLLECTING.set(false);
    COLLECTOR.set(None);
}

pub(super) fn enter(resource: &Rc<str>) {
    collect(|collector| {
        collector.charge();
        collector.frames.push(Frame {
            resource: Rc::clone(resource),
            event: collector.active.len().checked_sub(1),
            used: Time::default(),
        });
    });
}

pub(super) fn leave() {
    collect(Collector::leave);
}

pub(super) struct Event(());

impl Drop for Event {
    fn drop(&mut self) {
        collect(Collector::finish_event);
    }
}

pub(super) fn event(name: &[u8]) -> Event {
    collect(|collector| {
        let id = collector.event(name);
        collector.active.push(ActiveEvent {
            id,
            used: Time::default(),
        });
    });
    Event(())
}

pub(super) fn received<'a>(
    name: &[u8],
    payload: usize,
    resources: impl Iterator<Item = &'a Rc<str>>,
) {
    let bytes = (name.len() + payload) as u64;
    let count = |total: &mut Totals| {
        total.received += 1;
        total.received_bytes += bytes;
    };
    collect(|collector| {
        let id = collector.event(name);
        count(&mut collector.events[id].total);
        for resource in resources {
            count(&mut collector.resource(resource).total);
        }
    });
}

pub(super) fn sent(name: &[u8], payload: usize, broadcast: bool) {
    collect(|collector| {
        let receivers = if broadcast { collector.players } else { 1 };
        let bytes = (name.len() + payload) as u64 * receivers;
        let count = |total: &mut Totals| {
            total.sent += 1;
            total.sent_bytes += bytes;
        };
        let id = collector.event(name);
        count(&mut collector.events[id].total);
        if let Some(sender) = collector.frames.last() {
            let sender = Rc::clone(&sender.resource);
            count(&mut collector.resource(&sender).total);
        }
    });
}

pub(super) fn set_players(players: usize) {
    collect(|collector| collector.players = players as u64);
}

pub(super) fn milliseconds(nanoseconds: u64) -> f64 {
    (nanoseconds as f64 / 1e3).round() / 1e3
}

pub(super) fn per_second(amount: u64, seconds: f64) -> f64 {
    (amount as f64 / seconds * 1e3).round() / 1e3
}

pub(super) fn resource_row(name: &str, seconds: f64) -> ResourceRow {
    let mut row = ResourceRow {
        name: name.to_owned(),
        ..ResourceRow::default()
    };
    collect(|collector| {
        let Some(resource) = collector.resources.get_mut(name) else {
            return;
        };
        let Totals {
            cpu,
            received,
            received_bytes,
            sent,
            sent_bytes,
            ..
        } = resource.total;
        let shown = std::mem::replace(&mut resource.shown, resource.total);
        row.cpu = milliseconds(per_second(cpu - shown.cpu, seconds) as u64);
        row.longest = milliseconds(resource.longest);
        row.events_in = per_second(received - shown.received, seconds);
        row.bytes_in = per_second(received_bytes - shown.received_bytes, seconds);
        row.events_out = per_second(sent - shown.sent, seconds);
        row.bytes_out = per_second(sent_bytes - shown.sent_bytes, seconds);
    });
    row
}

pub(super) fn forget_stopped(running: &HashSet<&str>) {
    collect(|collector| {
        collector
            .resources
            .retain(|name, _| running.contains(name.as_ref()));
        for event in &mut collector.events {
            event
                .resources
                .retain(|name, _| running.contains(name.as_ref()));
        }
    });
}

pub(super) fn event_rows(seconds: f64) -> Vec<EventRow> {
    let mut rows = Vec::new();
    collect(|collector| {
        for event in &mut collector.events {
            let total = event.total;
            let shown = std::mem::replace(&mut event.shown, total);
            if total.calls + total.sent + total.received == 0 {
                continue;
            }
            let busiest = event.resources.iter().max_by_key(|(_, cpu)| **cpu);
            rows.push(EventRow {
                name: event.name.clone(),
                cpu: milliseconds(total.cpu),
                calls: total.calls,
                calls_per_second: per_second(total.calls - shown.calls, seconds),
                longest: milliseconds(event.longest),
                sent: total.sent,
                sent_per_second: per_second(total.sent - shown.sent, seconds),
                bytes_in: total.received_bytes,
                bytes_out: total.sent_bytes,
                resource: busiest.map(|(name, _)| name.to_string()),
            });
        }
    });
    rows.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    rows
}

#[cfg(test)]
mod tests;
