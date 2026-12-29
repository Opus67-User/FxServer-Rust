use std::{
    io::{self, Write},
    sync::{Mutex, MutexGuard, PoisonError},
};

use super::super::transfer::Status;

static LINE: Mutex<Line> = Mutex::new(Line {
    tasks: Vec::new(),
    visible: false,
});

struct Task {
    name: String,
    progress: Option<String>,
}

struct Line {
    tasks: Vec<Task>,
    visible: bool,
}

impl Line {
    fn begin(&mut self, name: &str) {
        self.tasks.push(Task {
            name: name.to_owned(),
            progress: None,
        });
    }

    fn end(&mut self, name: &str) {
        if let Some(index) = self.tasks.iter().rposition(|task| task.name == name) {
            self.tasks.remove(index);
        }
    }

    fn update(&mut self, name: &str, text: String) {
        match self.tasks.iter_mut().rfind(|task| task.name == name) {
            Some(task) => task.progress = Some(text),
            None => self.tasks.push(Task {
                name: name.to_owned(),
                progress: Some(text),
            }),
        }
    }

    fn text(&self) -> Option<String> {
        let task = self
            .tasks
            .iter()
            .find(|task| task.progress.is_some())
            .or(self.tasks.last())?;
        Some(match &task.progress {
            Some(progress) => format!("{}  {progress}", task.name),
            None => format!("{}...", task.name),
        })
    }

    fn draw(&mut self, output: &mut impl Write, width: usize, colors: bool) -> io::Result<()> {
        if self.visible {
            output.write_all(b"\r\x1b[2K")?;
        }
        let text = self.text();
        self.visible = text.is_some();
        if let Some(text) = text {
            let room = width.saturating_sub(PREFIX.len() + 1);
            let text: String = text.chars().take(room).collect();
            write_text(output, &text, colors)?;
        }
        output.flush()
    }

    fn print(
        &mut self,
        output: &mut impl Write,
        text: &str,
        width: usize,
        colors: bool,
    ) -> io::Result<()> {
        if self.visible {
            output.write_all(b"\r\x1b[2K")?;
            self.visible = false;
        }
        write_text(output, text, colors)?;
        output.write_all(b"\n")?;
        self.draw(output, width, colors)
    }
}

const PREFIX: &str = "  FXSERVER  /  ";

fn write_text(output: &mut impl Write, text: &str, colors: bool) -> io::Result<()> {
    if colors {
        write!(
            output,
            "  \x1b[96mFXSERVER\x1b[0m  /  \x1b[97m{text}\x1b[0m"
        )
    } else {
        write!(output, "{PREFIX}{text}")
    }
}

fn amount(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1048576.0)
}

fn describe(done: u64, total: Option<u64>, rate: f64) -> String {
    match total.filter(|total| *total > 0) {
        Some(total) => format!(
            "{:>3.0}%  {} / {} MiB  {rate:.1} MiB/s",
            (100.0 * done as f64 / total as f64).min(100.0),
            amount(done),
            amount(total)
        ),
        None => format!("{} MiB  {rate:.1} MiB/s", amount(done)),
    }
}

fn line() -> MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn redraw(change: impl FnOnce(&mut Line)) {
    let mut line = line();
    change(&mut line);
    let mut output = Vec::new();
    let _ = line.draw(
        &mut output,
        crate::console::terminal_width(),
        crate::console::colors_enabled(),
    );
    print!("{}", String::from_utf8_lossy(&output));
}

pub(super) fn begin(name: &str) {
    redraw(|line| line.begin(name));
}

pub(super) fn end(name: &str) {
    redraw(|line| line.end(name));
}

pub(super) fn report(status: &Status<'_>) {
    match status {
        Status::Progress(now) => {
            redraw(|line| line.update(now.name, describe(now.done, now.total, now.rate)));
        }
        Status::Finished(last) => end(last.name),
        Status::Detail(_) => {}
    }
}

pub(super) fn print(text: &str) {
    let mut line = line();
    let mut output = Vec::new();
    let _ = line.print(
        &mut output,
        text,
        crate::console::terminal_width(),
        crate::console::colors_enabled(),
    );
    print!("{}", String::from_utf8_lossy(&output));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Line {
        Line {
            tasks: Vec::new(),
            visible: false,
        }
    }

    fn drawn(line: &mut Line, width: usize) -> String {
        let mut output = Vec::new();
        line.draw(&mut output, width, false).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn parallel_tasks_share_one_line_and_leave_nothing_behind() {
        let mut line = empty();
        line.begin("Node.js runtime");
        line.begin("Download Node.js");
        line.begin("Download Cfx runtime");
        line.update(
            "Download Node.js",
            describe(1048576, Some(4 * 1048576), 2.0),
        );
        line.update("Download Cfx runtime", describe(1048576, None, 3.0));
        let first = drawn(&mut line, 100);
        assert_eq!(
            first,
            "  FXSERVER  /  Download Node.js   25%  1.0 / 4.0 MiB  2.0 MiB/s"
        );
        line.end("Download Node.js");
        assert_eq!(
            drawn(&mut line, 100),
            "\r\x1b[2K  FXSERVER  /  Download Cfx runtime  1.0 MiB  3.0 MiB/s"
        );
        line.end("Download Cfx runtime");
        assert_eq!(
            drawn(&mut line, 100),
            "\r\x1b[2K  FXSERVER  /  Node.js runtime..."
        );
        line.end("Node.js runtime");
        assert_eq!(drawn(&mut line, 100), "\r\x1b[2K");
        assert_eq!(drawn(&mut line, 100), "");
    }

    #[test]
    fn the_line_never_wraps_in_a_narrow_terminal() {
        let mut line = empty();
        line.begin("Verify installed Node.js");
        assert_eq!(drawn(&mut line, 30).chars().count(), 29);
    }

    #[test]
    fn messages_replace_the_line_and_stay_on_screen() {
        let mut line = empty();
        line.begin("Game host");
        drawn(&mut line, 100);
        let mut output = Vec::new();
        line.print(&mut output, "Saved", 100, false).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "\r\x1b[2K  FXSERVER  /  Saved\n  FXSERVER  /  Game host..."
        );
    }
}
