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
}

pub(crate) fn init(dashboard: bool) {
    OUTPUT.get_or_init(|| {
        let terminal = io::stdout().is_terminal();
        Output {
            styled: dashboard || terminal,
            colors: std::env::var_os("NO_COLOR").is_none()
                && (dashboard || (terminal && enable_colors())),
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

#[cfg(not(windows))]
fn enable_colors() -> bool {
    std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

#[cfg(fxserver_bundle)]
pub(crate) fn colors_enabled() -> bool {
    OUTPUT.get().is_some_and(|out| out.colors)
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

pub(crate) fn game_ready(address: std::net::SocketAddr, started: usize, slots: u16) {
    let banner = join_banner(address, started, slots);
    let colors = OUTPUT.get().is_some_and(|output| output.colors);
    let _ = io::stdout()
        .lock()
        .write_all(&terminal_text(banner.as_bytes(), colors));
}

fn join_banner(mut address: std::net::SocketAddr, started: usize, slots: u16) -> String {
    use std::net::{Ipv4Addr, Ipv6Addr};
    if address.ip().is_unspecified() {
        address.set_ip(if address.is_ipv4() {
            Ipv4Addr::LOCALHOST.into()
        } else {
            Ipv6Addr::LOCALHOST.into()
        });
    }
    let resources = if started == 1 {
        "resource"
    } else {
        "resources"
    };
    let capacity = if slots == 1 { "slot" } else { "slots" };
    format!(
        r#"
^5  _____  ^4 __   __    ^0FXSERVER^5-RUST
^5 |  ___| ^4 \ \ / /    ^2READY TO JOIN
^5 | |_    ^4  \ V /     ^0{started}^7 {resources} started  ^5|  ^0{slots}^7 {capacity}
^5 |  _|   ^4  /   \     ^7On this PC, open FiveM and press ^3F8
^5 |_|     ^4 /_/ \_\    ^2connect {address}^7

"#
    )
}

pub(crate) fn managed(name: &str, text: &str) {
    if styled() {
        line(&format!("script:{name}"), format_args!("{text}"), false);
    } else {
        println!("[script:{name}] {text}");
    }
}

pub(crate) fn line(channel: &str, message: std::fmt::Arguments<'_>, error: bool) {
    let _ = write(channel, format!("{message}\n").as_bytes(), error);
}

pub(crate) fn write(channel: &str, message: &[u8], error: bool) -> io::Result<()> {
    if !styled() && error {
        return io::stderr().lock().write_all(message);
    }
    let mut output = io::stdout().lock();
    if let Some(out) = OUTPUT.get().filter(|out| out.styled) {
        let mut writer = io::BufWriter::new(output);
        render(&mut writer, channel, message, out.colors, error)?;
        writer.flush()
    } else {
        output.write_all(message)?;
        output.flush()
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
        let hash = crate::hash::rage_hash(channel.bytes().map(|b| b.to_ascii_lowercase()));
        format!("\x1b[38;5;{}m[{label:>20}] \x1b[0m", 17 + hash % 214)
    } else {
        format!("[{label:>20}] ")
    };
    let text = terminal_text(message, colors);
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        result.write_all(prefix.as_bytes())?;
        if colors && error {
            let body = line
                .strip_suffix(b"\r\n")
                .or_else(|| line.strip_suffix(b"\n"))
                .unwrap_or(line);
            result.write_all(
                if body.starts_with(b"Warning:") || body.starts_with(b"[WARN]") {
                    COLORS[3]
                } else {
                    COLORS[1]
                },
            )?;
            result.write_all(body)?;
            result.write_all(RESET)?;
            result.write_all(&line[body.len()..])?;
        } else {
            result.write_all(line)?;
        }
    }
    Ok(())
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

fn terminal_text(text: &[u8], colors: bool) -> Cow<'_, [u8]> {
    if color_codes(text).next().is_none() {
        return Cow::Borrowed(text);
    }

    let mut rendered = Vec::with_capacity(text.len());
    let mut active: Option<&[u8]> = None;
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        let body = line
            .strip_suffix(b"\r\n")
            .or_else(|| line.strip_suffix(b"\n"))
            .unwrap_or(line);
        if let Some(color) = active {
            rendered.extend_from_slice(color);
        }
        let mut start = 0;
        for (index, digit) in color_codes(body) {
            rendered.extend_from_slice(&body[start..index]);
            let color = COLORS[usize::from(digit - b'0')];
            if colors {
                rendered.extend_from_slice(color);
                active = (digit != b'7').then_some(color);
            }
            start = index + 2;
        }
        rendered.extend_from_slice(&body[start..]);
        if active.is_some() {
            rendered.extend_from_slice(RESET);
        }
        rendered.extend_from_slice(&line[body.len()..]);
    }
    Cow::Owned(rendered)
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
    fn ready_banner_uses_a_connectable_address_and_the_bound_port() {
        for (bind, target) in [
            ("0.0.0.0:30120", "127.0.0.1:30120"),
            ("[::]:30121", "[::1]:30121"),
            ("192.0.2.10:32178", "192.0.2.10:32178"),
        ] {
            let banner = join_banner(bind.parse().unwrap(), 78, 48);
            let plain = terminal_text(banner.as_bytes(), false);
            let plain = std::str::from_utf8(&plain).unwrap();
            assert!(plain.contains("READY TO JOIN"));
            assert!(plain.contains("78 resources started  |  48 slots"));
            assert!(plain.contains(&format!("connect {target}\n")));
            assert!(!plain.contains(['^', '\x1b']));
            assert!(terminal_text(banner.as_bytes(), true).contains(&0x1b));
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
    fn renders_caret_colors_and_resets_each_terminal_line() {
        let text = b"^0a^1b^2c^3d^4e^5f^6g^7h^8i^9j";
        assert_eq!(
            terminal_text(text, true).as_ref(),
            b"\x1b[97ma\x1b[91mb\x1b[32mc\x1b[93md\x1b[94me\x1b[36mf\x1b[35mg\x1b[0mh\x1b[31mi\x1b[34mj\x1b[0m"
        );
        assert_eq!(
            terminal_text(b"^2first\r\nsecond\t^7plain ^x\x00\n", true).as_ref(),
            b"\x1b[32mfirst\x1b[0m\r\n\x1b[32msecond\t\x1b[0mplain ^x\x00\n"
        );
        assert_eq!(
            terminal_text(b"\x1b[32mplain ^x^\xff\x1b[0m", true).as_ref(),
            b"\x1b[32mplain ^x^\xff\x1b[0m"
        );
        assert_eq!(terminal_text(text, false).as_ref(), b"abcdefghij");
    }
}
