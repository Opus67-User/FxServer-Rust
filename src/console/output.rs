use std::{
    collections::VecDeque,
    io::{self, IsTerminal, Write},
    sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

const CAPACITY: usize = 1024 * 1024;
const LINES: usize = 5000;
const CHUNK: usize = 32 * 1024;
const STALLED: Duration = Duration::from_millis(500);

static TERMINAL: OnceLock<Terminal> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stream {
    Output,
    Error,
}

struct Terminal {
    output: bool,
    error: bool,
    queue: Queue,
}

struct Chunk {
    stream: Stream,
    text: Vec<u8>,
    lines: usize,
}

struct State {
    chunks: VecDeque<Chunk>,
    bytes: usize,
    lines: usize,
    skipped: usize,
    writing: bool,
    progress: Instant,
}

struct Queue {
    state: Mutex<State>,
    changed: Condvar,
    capacity: usize,
}

pub(super) fn init() {
    let output = io::stdout().is_terminal();
    let error = io::stderr().is_terminal();
    if (output || error)
        && TERMINAL.get().is_none()
        && let Ok(writer) = thread::Builder::new().name("console".to_owned()).spawn(|| {
            thread::park();
            if let Some(terminal) = TERMINAL.get() {
                terminal.queue.run(show);
            }
        })
    {
        let _ = TERMINAL.set(Terminal {
            output,
            error,
            queue: Queue::new(CAPACITY),
        });
        writer.thread().unpark();
    }
}

pub(crate) fn write(stream: Stream, text: &[u8]) -> io::Result<()> {
    match queue(stream) {
        Some(queue) => {
            queue.push(stream, text);
            Ok(())
        }
        None => stream.write(text),
    }
}

#[cfg(not(test))]
pub(crate) fn print(stream: Stream, text: std::fmt::Arguments<'_>) {
    let _ = write(stream, std::fmt::format(text).as_bytes());
}

pub(crate) fn flush(limit: Duration) {
    if let Some(terminal) = TERMINAL.get() {
        terminal.queue.flush(limit);
    }
}

pub(crate) fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if queue(Stream::Error).is_none() {
            previous(info);
            return;
        }
        let thread = thread::current();
        let trace = std::backtrace::Backtrace::capture();
        let trace = if trace.status() == std::backtrace::BacktraceStatus::Captured {
            format!("stack backtrace:\n{trace}")
        } else {
            "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace".into()
        };
        let text = format!(
            "\nthread '{}' {info}\n{trace}\n",
            thread.name().unwrap_or("<unnamed>")
        );
        let _ = write(Stream::Error, text.as_bytes());
        flush(Duration::from_secs(1));
    }));
}

fn queue(stream: Stream) -> Option<&'static Queue> {
    let terminal = TERMINAL.get()?;
    let queued = match stream {
        Stream::Output => terminal.output,
        Stream::Error => terminal.error,
    };
    queued.then_some(&terminal.queue)
}

fn show(stream: Stream, text: &[u8]) {
    let _ = if cfg!(windows) {
        stream.write(String::from_utf8_lossy(text).as_bytes())
    } else {
        stream.write(text)
    };
}

impl Stream {
    fn write(self, text: &[u8]) -> io::Result<()> {
        match self {
            Self::Output => {
                let mut output = io::stdout().lock();
                output.write_all(text)?;
                output.flush()
            }
            Self::Error => io::stderr().lock().write_all(text),
        }
    }
}

impl State {
    fn skip_oldest(&mut self) {
        if let Some(chunk) = self.chunks.pop_front() {
            self.bytes -= chunk.text.len();
            self.lines -= chunk.lines;
            self.skipped += chunk.lines.max(1);
        }
    }

    fn full(&self, bytes: usize, lines: usize, capacity: usize) -> bool {
        !self.chunks.is_empty() && (self.bytes + bytes > capacity || self.lines + lines > LINES)
    }

    fn patience(&self) -> Option<Duration> {
        STALLED
            .checked_sub(self.progress.elapsed())
            .filter(|patience| !patience.is_zero())
    }
}

impl Queue {
    fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(State {
                chunks: VecDeque::new(),
                bytes: 0,
                lines: 0,
                skipped: 0,
                writing: false,
                progress: Instant::now(),
            }),
            changed: Condvar::new(),
            capacity,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, limit: Duration) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(state, limit)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    fn push(&self, stream: Stream, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        let lines = text.iter().filter(|&&byte| byte == b'\n').count();
        let mut state = self.lock();
        while state.full(text.len(), lines, self.capacity) {
            match state.patience() {
                Some(patience) => state = self.wait(state, patience),
                None => state.skip_oldest(),
            }
        }
        state.bytes += text.len();
        state.lines += lines;
        match state.chunks.back_mut() {
            Some(chunk) if chunk.stream == stream && chunk.text.len() + text.len() <= CHUNK => {
                chunk.text.extend_from_slice(text);
                chunk.lines += lines;
            }
            _ => state.chunks.push_back(Chunk {
                stream,
                text: text.to_vec(),
                lines,
            }),
        }
        if !state.writing && state.chunks.len() == 1 {
            state.progress = Instant::now();
            drop(state);
            self.changed.notify_all();
        }
    }

    fn next(&self) -> (usize, Chunk) {
        let mut state = self.lock();
        loop {
            if let Some(chunk) = state.chunks.pop_front() {
                state.bytes -= chunk.text.len();
                state.lines -= chunk.lines;
                state.writing = true;
                return (std::mem::take(&mut state.skipped), chunk);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn run(&self, mut show: impl FnMut(Stream, &[u8])) {
        let mut open_line = false;
        loop {
            let (skipped, chunk) = self.next();
            if skipped > 0 {
                if open_line {
                    show(chunk.stream, b"\n");
                }
                let notice = format!(
                    "^3Warning: The console window was paused. {skipped} lines were left out.^7\n"
                );
                show(
                    chunk.stream,
                    &super::rendered(super::SERVER, notice.as_bytes(), false),
                );
            }
            show(chunk.stream, &chunk.text);
            open_line = !chunk.text.ends_with(b"\n");
            let mut state = self.lock();
            state.writing = false;
            state.progress = Instant::now();
            drop(state);
            self.changed.notify_all();
        }
    }

    fn flush(&self, limit: Duration) {
        let started = Instant::now();
        let mut state = self.lock();
        while state.writing || !state.chunks.is_empty() {
            let Some(patience) = state
                .patience()
                .zip(limit.checked_sub(started.elapsed()))
                .map(|(patience, rest)| patience.min(rest))
                .filter(|patience| !patience.is_zero())
            else {
                return;
            };
            state = self.wait(state, patience);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};

    use super::*;

    struct Window {
        queue: Arc<Queue>,
        paused: Arc<Mutex<()>>,
        shown: mpsc::Receiver<(Stream, Vec<u8>)>,
    }

    fn window(capacity: usize) -> Window {
        let queue = Arc::new(Queue::new(capacity));
        let paused = Arc::new(Mutex::new(()));
        let (sender, shown) = mpsc::channel();
        let (writer, gate) = (Arc::clone(&queue), Arc::clone(&paused));
        thread::spawn(move || {
            writer.run(|stream, text| {
                drop(gate.lock().unwrap());
                let _ = sender.send((stream, text.to_vec()));
            });
        });
        Window {
            queue,
            paused,
            shown,
        }
    }

    fn text(window: &Window) -> String {
        window.queue.flush(Duration::from_secs(5));
        let bytes = window.shown.try_iter().flat_map(|(_, text)| text).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn a_working_window_shows_every_line_in_order() {
        let window = window(4096);
        let mut expected = String::new();
        for index in 0..20_000 {
            let line = format!("line {index}\n");
            let stream = if index % 3 == 0 {
                Stream::Error
            } else {
                Stream::Output
            };
            window.queue.push(stream, line.as_bytes());
            expected.push_str(&line);
        }
        assert_eq!(text(&window), expected);
    }

    #[test]
    fn a_paused_window_never_blocks_and_reports_the_skipped_lines_once() {
        let window = window(256 * 1024);
        let pause = window.paused.lock().unwrap();
        window.queue.push(Stream::Output, b"first\n");
        thread::sleep(STALLED);
        let started = Instant::now();
        let total = 100_000;
        for index in 0..total {
            window
                .queue
                .push(Stream::Output, format!("line {index}\n").as_bytes());
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        {
            let state = window.queue.lock();
            assert!(state.bytes <= window.queue.capacity && state.lines <= LINES);
        }
        let started = Instant::now();
        window.queue.flush(Duration::from_secs(60));
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(pause);
        while !window.queue.lock().chunks.is_empty() {
            thread::sleep(Duration::from_millis(5));
        }

        let text = text(&window);
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("first"));
        let skipped: usize = lines
            .next()
            .and_then(|line| line.split_once("paused. "))
            .and_then(|(_, rest)| rest.split_once(" lines were left out."))
            .and_then(|(count, _)| count.parse().ok())
            .unwrap();
        assert!(skipped > 0);
        let rest: Vec<_> = lines.collect();
        assert_eq!(rest.len() + skipped, total);
        assert_eq!(rest[0], format!("line {skipped}"));
        assert_eq!(rest[rest.len() - 1], format!("line {}", total - 1));
    }
}
