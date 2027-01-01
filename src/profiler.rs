mod files;
pub(crate) mod functions;
#[cfg(test)]
mod tests;

use std::{ops::RangeInclusive, path::Path, sync::Arc, time::Instant};

use axum::body::Bytes;
use serde::Serialize;
use serde_json::{Value, json};

use crate::config::{SharedStartupState, StartupState};

const MAX_TRACE_EVENTS: usize = 500_000;
const MAX_OPEN_SPANS: usize = 1024;
const MAX_LABEL_BYTES: usize = 1024;
const CATEGORY: &str = "blink.user_timing";
const COMMANDS: [(&str, RangeInclusive<usize>, &str); 7] = [
    ("help", 0..=0, ""),
    ("record", 1..=1, " start | <frames> | stop"),
    ("resource", 1..=2, " <resource, frames> | stop"),
    ("save", 1..=1, " <filename>"),
    ("saveJSON", 1..=1, " <filename>"),
    ("status", 0..=0, ""),
    ("view", 0..=1, " [filename]"),
];
const TIMELINE: &str = "disabled-by-default-devtools.timeline.frame";

#[derive(Default)]
pub(crate) struct Profiler {
    recording: Option<Recording>,
    retained: Vec<Event>,
    published: Option<Bytes>,
    generation: u64,
}

struct Recording {
    start: Instant,
    events: Vec<Event>,
    spans: Vec<OpenSpan>,
    remaining_frames: Option<u32>,
    resource: bool,
    stopping: bool,
}

struct OpenSpan {
    index: usize,
    owner: Option<String>,
    rejected_depth: usize,
}

#[derive(Serialize)]
struct Event {
    cat: &'static str,
    #[serde(serialize_with = "serialize_name")]
    name: Arc<str>,
    ph: &'static str,
    ts: u64,
    pid: u32,
    tid: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    args: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    s: Option<&'static str>,
}

fn serialize_name<S: serde::Serializer>(name: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(name)
}

pub(crate) struct ResourceSpan<'a> {
    state: &'a SharedStartupState,
    generation: u64,
    index: usize,
}

impl Drop for ResourceSpan<'_> {
    fn drop(&mut self) {
        let profiler = &mut StartupState::write(self.state).profiler;
        if profiler.generation == self.generation
            && let Some(recording) = profiler.recording.as_mut()
        {
            recording.end(self.index);
        }
    }
}

impl Event {
    fn new(
        cat: &'static str,
        name: impl Into<Arc<str>>,
        phase: &'static str,
        time: u64,
        tid: u32,
    ) -> Self {
        Self {
            cat,
            name: name.into(),
            ph: phase,
            ts: time,
            pid: 1,
            tid,
            args: None,
            s: (phase == "I").then_some("t"),
        }
    }

    fn metadata(kind: &str, name: &str, tid: u32) -> Self {
        let mut event = Self::new("__metadata", kind, "M", 0, tid);
        event.args = Some(json!({"name": name}));
        event
    }
}

impl Recording {
    fn time(&self) -> u64 {
        self.start.elapsed().as_micros() as u64
    }

    fn begin(&mut self, label: String, owner: Option<String>) -> Option<usize> {
        if self.events.len() + self.spans.len() + 2 > MAX_TRACE_EVENTS
            || self.spans.len() >= MAX_OPEN_SPANS
        {
            return None;
        }
        let index = self.events.len();
        self.events
            .push(Event::new(CATEGORY, label, "B", self.time(), 2));
        self.spans.push(OpenSpan {
            index,
            owner,
            rejected_depth: 0,
        });
        Some(index)
    }

    fn last_scope(&mut self, owner: &str) -> Option<&mut OpenSpan> {
        self.spans
            .iter_mut()
            .rev()
            .find(|span| span.owner.as_deref() == Some(owner))
    }

    fn end(&mut self, index: usize) {
        let Some(position) = self.spans.iter().rposition(|span| span.index == index) else {
            return;
        };
        let open = self.spans.split_off(position);
        let now = self.time();
        for span in open.into_iter().rev() {
            let name = self.events[span.index].name.clone();
            self.events.push(Event::new(CATEGORY, name, "E", now, 2));
        }
    }

    fn frame(&mut self, name: &str) {
        if self.events.len() + self.spans.len() < MAX_TRACE_EVENTS {
            self.events
                .push(Event::new(TIMELINE, name, "I", self.time(), 1));
        }
    }
}

fn frame_count(value: &str) -> Option<Option<u32>> {
    let number = value.parse::<i32>().ok()?;
    Some(u32::try_from(number).ok().filter(|&frames| frames != 0))
}

impl Profiler {
    pub(crate) fn recording(&self) -> bool {
        self.recording.is_some()
    }

    pub(crate) fn enter(&mut self, owner: &str, name: &str) {
        if let Some(recording) = self.recording.as_mut() {
            let label = &name[..name.floor_char_boundary(MAX_LABEL_BYTES)];
            if recording
                .begin(label.to_owned(), Some(owner.to_owned()))
                .is_none()
                && let Some(span) = recording.last_scope(owner)
            {
                span.rejected_depth = span.rejected_depth.saturating_add(1);
            }
        }
    }

    pub(crate) fn exit(&mut self, owner: &str) {
        if let Some(recording) = self.recording.as_mut()
            && let Some(span) = recording.last_scope(owner)
        {
            if span.rejected_depth > 0 {
                span.rejected_depth -= 1;
                return;
            }
            let index = span.index;
            recording.end(index);
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        if let Some(recording) = self.recording.as_mut() {
            recording.frame("BeginFrame");
        }
    }

    pub(crate) fn end_frame(&mut self) -> bool {
        let Some(recording) = self.recording.as_mut() else {
            return false;
        };
        recording.frame("DrawFrame");
        if recording.stopping {
            return self.stop();
        }
        if let Some(remaining) = recording.remaining_frames.as_mut() {
            *remaining -= 1;
            if *remaining == 0 {
                return self.stop();
            }
        }
        false
    }

    fn start(&mut self, frames: Option<u32>, resource: Option<&str>) {
        self.generation = self.generation.wrapping_add(1);
        let start = Instant::now();
        if let Some(resource) = resource {
            functions::begin(start, resource);
        }
        self.recording = Some(Recording {
            start,
            events: vec![
                Event::metadata("process_name", "Browser", 1),
                Event::metadata("thread_name", "CrBrowserMain", 1),
                Event::metadata("thread_name", "CrRendererMain", 2),
            ],
            spans: Vec::new(),
            remaining_frames: frames,
            resource: resource.is_some(),
            stopping: false,
        });
    }

    fn stop(&mut self) -> bool {
        let Some(mut recording) = self.recording.take() else {
            return false;
        };
        if let Some(first) = recording.spans.first() {
            recording.end(first.index);
        }
        if recording.resource {
            recording.events.append(&mut functions::finish());
        }
        self.retained = recording.events;
        true
    }

    fn trace(&self) -> Result<Bytes, serde_json::Error> {
        Self::serialize_trace(&self.retained)
    }

    fn serialize_trace(events: &[Event]) -> Result<Bytes, serde_json::Error> {
        #[derive(Serialize)]
        struct Trace<'a> {
            #[serde(rename = "traceEvents")]
            events: &'a [Event],
        }
        serde_json::to_vec(&Trace { events }).map(Bytes::from)
    }

    pub(crate) fn published(&self) -> Option<Bytes> {
        self.published.clone()
    }

    fn status(&self) -> String {
        let recording = match &self.recording {
            Some(Recording {
                remaining_frames: Some(frames),
                ..
            }) => format!("Yes ({frames})"),
            Some(_) => "Yes".to_owned(),
            None => "No".to_owned(),
        };
        let events = self
            .recording
            .as_ref()
            .map_or(&self.retained, |recording| &recording.events);
        let frames = events
            .iter()
            .filter(|event| &*event.name == "BeginFrame" && event.cat == TIMELINE)
            .count();
        let scopes = events.iter().filter(|event| event.cat == CATEGORY).count();
        format!(
            "Recording: {recording}\nBuffer: {} events over {frames} frames\n",
            scopes + functions::count()
        )
    }

    fn stop_command(&mut self) -> Option<&'static str> {
        match &mut self.recording {
            Some(recording) if recording.resource => {
                recording.stopping = true;
                Some("Stopping the recording\n")
            }
            _ => self.stop().then_some("Stopped the recording\n"),
        }
    }

    pub(crate) fn command(&mut self, arguments: &[&str], root: &Path) -> String {
        let name = arguments.first().copied().unwrap_or("help");
        let Some((_, counts, _)) = COMMANDS.iter().find(|(known, ..)| *known == name) else {
            return format!(
                "`profiler {name}` not found. See `profiler help` for available commands\n"
            );
        };
        let passed = arguments.len().saturating_sub(1);
        if !counts.contains(&passed) {
            return format!(
                "Argument count mismatch (passed {passed}, wanted {})\n",
                counts.end()
            );
        }
        match arguments {
            ["status"] => self.status(),
            ["record", "stop"] => self.stop_command().unwrap_or_default().to_owned(),
            ["resource", "stop"] => self
                .stop_command()
                .unwrap_or("No active recording\n")
                .to_owned(),
            ["resource", _] => String::new(),
            ["record", _] | ["resource", ..] if self.recording() => {
                "A recording is already taking place\n".to_owned()
            }
            ["record", value] => {
                let Some(frames) = frame_count(value).or((*value == "start").then_some(None))
                else {
                    return "Invalid argument to `profiler record` expected 'start', 'stop' or an integer\n".to_owned();
                };
                self.start(frames, None);
                "Started recording\n".to_owned()
            }
            ["resource", resource, value] => {
                let Some(frames) = frame_count(value).or(value.is_empty().then_some(None)) else {
                    return "Expected frame integer value\n".to_owned();
                };
                self.start(frames, Some(resource));
                "Started recording\n".to_owned()
            }
            ["view"] if self.recording() => "Cannot view: profiler is active.\n".to_owned(),
            ["view"] => match self.trace() {
                Ok(trace) => {
                    self.published = Some(trace);
                    "Building profile results\n".to_owned()
                }
                Err(error) => format!("Could not build profile results: {error}\n"),
            },
            ["view", file] => match files::load(root, file) {
                Ok(trace) => {
                    self.published = Some(trace);
                    "Building profile results\n".to_owned()
                }
                Err(error) => format!("profiler view failed: {error}\n"),
            },
            [command @ ("save" | "saveJSON"), file] => {
                let path = root.join(file);
                let result = files::save(root, file, self, *command == "saveJSON");
                match result {
                    Ok(()) => "Save complete\n".to_owned(),
                    Err(error) => format!(
                        "Could not save profiler trace {}: {error}\n",
                        path.display()
                    ),
                }
            }
            _ => COMMANDS
                .iter()
                .map(|(name, _, usage)| format!("profiler {name}{usage}\n"))
                .collect(),
        }
    }
}

pub(crate) fn resource<'a>(
    state: &'a SharedStartupState,
    resource: &str,
    cause: &str,
) -> Option<ResourceSpan<'a>> {
    if !StartupState::read(state).profiler.recording() {
        return None;
    }
    let mut startup = StartupState::write(state);
    let profiler = &mut startup.profiler;
    let generation = profiler.generation;
    let recording = profiler.recording.as_mut()?;
    let index = recording.begin(format!("{cause} ({resource})"), None)?;
    Some(ResourceSpan {
        state,
        generation,
        index,
    })
}
