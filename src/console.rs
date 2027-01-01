pub(crate) mod filters;
pub(crate) mod output;

use std::{
    borrow::Cow,
    io::{self, IsTerminal, Write},
    sync::OnceLock,
};

pub(crate) const SERVER: &str = "fxserver-rust";
static OUTPUT: OnceLock<Output> = OnceLock::new();

struct Output {
    styled: bool,
    colors: bool,
    live: bool,
}

pub(crate) fn init(dashboard: bool) {
    OUTPUT.get_or_init(|| {
        let terminal = io::stdout().is_terminal();
        #[cfg(windows)]
        disable_quick_edit();
        let live = terminal && enable_colors();
        output::init();
        Output {
            styled: dashboard || terminal,
            colors: std::env::var_os("NO_COLOR").is_none() && (dashboard || live),
            live,
        }
    });
}

#[cfg(windows)]
fn enable_colors() -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, SetConsoleMode,
    };
    let handle = io::stdout().as_raw_handle();
    let mut mode = 0;
    unsafe {
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(windows)]
fn disable_quick_edit() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{
        ENABLE_EXTENDED_FLAGS, ENABLE_QUICK_EDIT_MODE, GetConsoleMode, SetConsoleMode,
    };
    let handle = io::stdin().as_raw_handle();
    let mut mode = 0;
    unsafe {
        if GetConsoleMode(handle, &mut mode) != 0 {
            SetConsoleMode(
                handle,
                (mode & !ENABLE_QUICK_EDIT_MODE) | ENABLE_EXTENDED_FLAGS,
            );
        }
    }
}

#[cfg(not(windows))]
fn enable_colors() -> bool {
    std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

#[cfg(any(fxserver_bundle, target_os = "linux"))]
pub(crate) fn colors_enabled() -> bool {
    OUTPUT.get().is_some_and(|out| out.colors)
}

pub(crate) fn live() -> bool {
    OUTPUT.get().is_some_and(|out| out.live)
}

pub(crate) fn styled() -> bool {
    OUTPUT.get().is_some_and(|out| out.styled)
}

macro_rules! info {
    ($($arg:tt)*) => {
        $crate::console::line($crate::console::SERVER, format_args!($($arg)*), false)
    };
}
pub(crate) use info;

macro_rules! error {
    ($($arg:tt)*) => {
        $crate::console::line($crate::console::SERVER, format_args!($($arg)*), true)
    };
}
pub(crate) use error;

pub(crate) fn game_ready(started: usize) {
    let colors = OUTPUT.get().is_some_and(|out| out.colors);
    let banner = join_banner(started, terminal_width());
    let mut text = Vec::new();
    let _ = write_lines(&mut text, b"", banner.as_bytes(), colors, false);
    let _ = output::write(output::Stream::Output, &text);
}

pub(crate) fn terminal_width() -> usize {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Console::{
            CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo,
        };
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        if unsafe { GetConsoleScreenBufferInfo(io::stdout().as_raw_handle(), &mut info) } != 0 {
            return (info.srWindow.Right - info.srWindow.Left + 1) as usize;
        }
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(80)
}

fn join_banner(started: usize, width: usize) -> String {
    let resources = if started == 1 {
        "resource"
    } else {
        "resources"
    };
    if width < 56 {
        return format!(
            "\n  ^5F^4X^7  /  ^0FxServer-Rust^7\n  ^0{started}^7 {resources} started\n\n"
        );
    }
    format!(
        r#"
^5   _____  ^4 __   __^7
^5  |  ___| ^4 \ \ / /    ^0FxServer-Rust^7
^5  | |_    ^4  \ V /     ^0{started}^7 {resources} started
^5  |  _|   ^4  /   \^7
^5  |_|     ^4 /_/ \_\^7

"#
    )
}

pub(crate) fn script(name: &str, text: &str) {
    let channel = format!("script:{name}");
    if styled() {
        line(&channel, format_args!("{text}"), false);
    } else {
        line(&channel, format_args!("[{channel}] {text}"), false);
    }
}

pub(crate) fn line(channel: &str, message: std::fmt::Arguments<'_>, error: bool) {
    let _ = write(channel, format!("{message}\n").as_bytes(), error);
}

pub(crate) fn write(channel: &str, message: &[u8], error: bool) -> io::Result<()> {
    if filters::visibility(channel) != filters::Visibility::Shown {
        return Ok(());
    }
    let stream = if !styled() && error {
        output::Stream::Error
    } else {
        output::Stream::Output
    };
    output::write(stream, &rendered(channel, message, error))
}

fn rendered<'a>(channel: &str, message: &'a [u8], error: bool) -> Cow<'a, [u8]> {
    match OUTPUT.get().filter(|out| out.styled) {
        Some(out) => {
            let mut text = Vec::with_capacity(message.len() + 64);
            let _ = render(&mut text, channel, message, out.colors, error);
            text.into()
        }
        None => message.into(),
    }
}

fn render(
    result: &mut impl Write,
    channel: &str,
    message: &[u8],
    colors: bool,
    error: bool,
) -> io::Result<()> {
    let label: String = channel
        .chars()
        .take(20)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    let prefix = if colors {
        let color = match channel {
            SERVER => 255,
            "resources" => 110,
            _ => {
                let hash = crate::hash::rage_hash(channel.bytes().map(|b| b.to_ascii_lowercase()));
                17 + hash % 214
            }
        };
        format!("\x1b[38;5;{color}m[{label:>20}] \x1b[0m")
    } else {
        format!("[{label:>20}] ")
    };
    write_lines(result, prefix.as_bytes(), message, colors, error)
}

const RESET: &[u8] = b"\x1b[0m";
const COLORS: [&[u8]; 10] = [
    b"\x1b[97m",
    b"\x1b[91m",
    b"\x1b[32m",
    b"\x1b[93m",
    b"\x1b[94m",
    b"\x1b[36m",
    b"\x1b[35m",
    RESET,
    b"\x1b[31m",
    b"\x1b[34m",
];

fn color_codes(text: &[u8]) -> impl Iterator<Item = (usize, u8)> {
    text.windows(2).enumerate().filter_map(|(index, pair)| {
        (pair[0] == b'^' && pair[1].is_ascii_digit()).then_some((index, pair[1]))
    })
}

fn diagnostic_color(mut body: &[u8]) -> &'static [u8] {
    while let [b'^', b'0'..=b'9', rest @ ..] = body {
        body = rest;
    }
    if body.starts_with(b"Warning:") || body.starts_with(b"[WARN]") {
        COLORS[3]
    } else {
        COLORS[1]
    }
}

fn write_lines(
    result: &mut impl Write,
    prefix: &[u8],
    text: &[u8],
    colors: bool,
    error: bool,
) -> io::Result<()> {
    let mut active = None;
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        result.write_all(prefix)?;
        let body = line
            .strip_suffix(b"\r\n")
            .or_else(|| line.strip_suffix(b"\n"))
            .unwrap_or(line);
        let initial = active.or_else(|| (colors && error).then(|| diagnostic_color(body)));
        if let Some(color) = initial {
            result.write_all(color)?;
        }
        let mut start = 0;
        for (index, digit) in color_codes(body) {
            result.write_all(&body[start..index])?;
            if colors {
                let color = COLORS[usize::from(digit - b'0')];
                if index != 0 || initial != Some(color) {
                    result.write_all(color)?;
                }
                active = (digit != b'7').then_some(color);
            }
            start = index + 2;
        }
        result.write_all(&body[start..])?;
        if active.is_some() || (initial.is_some() && start == 0) {
            result.write_all(RESET)?;
        }
        result.write_all(&line[body.len()..])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(channel: &str, message: &[u8], colors: bool, error: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        super::render(&mut bytes, channel, message, colors, error).unwrap();
        bytes
    }

    #[test]
    fn ready_banner_keeps_logo_and_status_inside_a_standard_terminal() {
        let banner = join_banner(78, 80);
        let plain = String::from_utf8(terminal_text(banner.as_bytes(), false)).unwrap();
        assert_eq!(plain.trim().lines().count(), 5);
        assert!(plain.lines().all(|line| line.chars().count() < 64));
        assert!(plain.contains(r"|  ___|  \ \ / /"));
        assert!(plain.contains("FxServer-Rust"));
        assert!(plain.contains("78 resources started"));
        assert!(!plain.contains("READY TO JOIN") && !plain.contains("F I V E M"));
        assert!(!plain.contains("F8") && !plain.contains("connect "));
        assert!(!plain.contains(['^', '\x1b']));
        let small = join_banner(1, 40);
        let small = String::from_utf8(terminal_text(small.as_bytes(), false)).unwrap();
        assert!(small.lines().all(|line| line.chars().count() < 40));
        assert!(small.contains("FX  /  FxServer-Rust"));
        assert!(!small.contains("READY TO JOIN"));
        assert!(small.contains("1 resource started"));
        for text in [plain, small] {
            assert!(!text.contains("slot") && !text.contains("Fog of War"));
        }
    }

    #[test]
    fn aligns_channels_on_every_line_without_splitting_unicode() {
        assert_eq!(
            render(SERVER, b"one\r\ntwo\n", false, false),
            b"[       fxserver-rust] one\r\n[       fxserver-rust] two\n"
        );
        let text = render("script:123456789012\u{e9}x", b"ok", false, false);
        assert_eq!(text, "[script:123456789012\u{e9}] ok".as_bytes());
        let error = render("resources", b"failure\n", true, true);
        assert!(error.ends_with(b"\x1b[91mfailure\x1b[0m\n"));
    }

    #[test]
    fn warning_color_and_reset_are_applied_once() {
        let warning = "^3Warning: próba\r\n".as_bytes();
        assert_eq!(
            render(SERVER, warning, false, true),
            "[       fxserver-rust] Warning: próba\r\n".as_bytes()
        );
        let colored = render(SERVER, warning, true, true);
        assert!(
            colored.ends_with(b"] \x1b[0m\x1b[93mWarning: pr\xc3\xb3ba\x1b[0m\r\n"),
            "{:?}",
            String::from_utf8_lossy(&colored)
        );
    }

    #[test]
    fn classifies_warnings_after_leading_color_codes() {
        assert_eq!(diagnostic_color(b"^3Warning: test"), COLORS[3]);
        assert_eq!(diagnostic_color(b"^7^3[WARN] test"), COLORS[3]);
        assert_eq!(diagnostic_color(b"^xWarning: test"), COLORS[1]);
    }

    fn terminal_text(text: &[u8], colors: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_lines(&mut bytes, b"", text, colors, false).unwrap();
        bytes
    }

    #[test]
    fn renders_caret_colors_and_resets_each_terminal_line() {
        let text = b"^0a^1b^2c^3d^4e^5f^6g^7h^8i^9j";
        assert_eq!(
            terminal_text(text, true),
            b"\x1b[97ma\x1b[91mb\x1b[32mc\x1b[93md\x1b[94me\x1b[36mf\x1b[35mg\x1b[0mh\x1b[31mi\x1b[34mj\x1b[0m"
        );
        assert_eq!(
            terminal_text(b"^2first\r\nsecond\t^7plain ^x\x00\n", true),
            b"\x1b[32mfirst\x1b[0m\r\n\x1b[32msecond\t\x1b[0mplain ^x\x00\n"
        );
        assert_eq!(
            terminal_text(b"\x1b[32mplain ^x^\xff\x1b[0m", true),
            b"\x1b[32mplain ^x^\xff\x1b[0m"
        );
        assert_eq!(terminal_text(text, false), b"abcdefghij");
    }
}
