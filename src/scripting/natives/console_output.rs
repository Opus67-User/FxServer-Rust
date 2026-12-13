use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

use mlua::{Lua, LuaString, MultiValue, Value};

use crate::scripting::natives::references::{References, RetainedReference};

const RECORD_LIMIT: usize = 1500;
const BYTE_LIMIT: usize = 1024 * 1024;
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

pub(in crate::scripting) fn terminal_text(text: &[u8], colors: bool) -> Cow<'_, [u8]> {
    if !colors || color_codes(text).next().is_none() {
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
            rendered.extend_from_slice(color);
            active = (digit != b'7').then_some(color);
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

#[derive(Default)]
pub(in crate::scripting) struct ConsoleOutput {
    records: RefCell<VecDeque<Vec<u8>>>,
    bytes: Cell<usize>,
    listeners: RefCell<BTreeMap<String, Vec<Rc<RetainedReference>>>>,
    delivering: Cell<bool>,
}

impl ConsoleOutput {
    pub(super) fn register(&self, owner: &str, reference: RetainedReference) {
        self.listeners
            .borrow_mut()
            .entry(owner.to_owned())
            .or_default()
            .push(Rc::new(reference));
    }

    pub(in crate::scripting) fn remove_resource(&self, owner: &str) {
        self.listeners.borrow_mut().remove(owner);
    }

    pub(in crate::scripting) fn buffer(&self, lua: &Lua) -> mlua::Result<LuaString> {
        let records = self.records.borrow();
        let data = records
            .iter()
            .flat_map(|record| record.iter().copied())
            .collect::<Vec<_>>();
        lua.create_string(data)
    }

    pub(in crate::scripting) fn record(
        &self,
        references: &Rc<References>,
        channel: &str,
        message: &[u8],
    ) {
        let recent = &message[message.len().saturating_sub(BYTE_LIMIT)..];
        {
            let mut records = self.records.borrow_mut();
            let mut bytes = self.bytes.get() + recent.len();
            if records.len() == RECORD_LIMIT {
                bytes -= records.pop_front().expect("full console buffer").len();
            }
            while bytes > BYTE_LIMIT {
                let excess = bytes - BYTE_LIMIT;
                let oldest = records
                    .front_mut()
                    .expect("console buffer exceeds byte limit");
                if oldest.len() > excess {
                    oldest.drain(..excess);
                    bytes -= excess;
                } else {
                    bytes -= records
                        .pop_front()
                        .expect("console buffer exceeds byte limit")
                        .len();
                }
            }
            records.push_back(recent.to_vec());
            self.bytes.set(bytes);
        }

        if self.delivering.replace(true) {
            return;
        }
        let callbacks = self
            .listeners
            .borrow()
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        for callback in callbacks {
            let report = |result: mlua::Result<MultiValue>| {
                if let Err(error) = result {
                    eprintln!("Console listener failed: {error:#}");
                }
            };
            let result = (|| {
                let Some((lua, function)) = callback.resolve()? else {
                    return Ok(None);
                };
                let args = MultiValue::from_vec(vec![
                    Value::String(lua.create_string(channel)?),
                    Value::String(lua.create_string(message)?),
                ]);
                references.start_callback(&lua, None, function, args, report)
            })();
            match result {
                Ok(Some(result)) => report(result),
                Ok(None) => {}
                Err(error) => report(Err(error)),
            }
        }
        self.delivering.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(terminal_text(text, false).as_ref(), text);
    }

    #[test]
    fn keeps_the_latest_console_fragments_and_bytes() -> mlua::Result<()> {
        let console = ConsoleOutput::default();
        let references = Rc::new(References::default());
        let lua = Lua::new();
        console.record(&references, "test", b"evicted");
        for _ in 0..RECORD_LIMIT {
            console.record(&references, "test", b"x");
        }
        assert_eq!(
            console.buffer(&lua)?.as_bytes().as_ref(),
            vec![b'x'; RECORD_LIMIT]
        );

        console.record(&references, "test", &vec![b'y'; BYTE_LIMIT + 1]);
        console.record(&references, "test", b"\n");
        let buffer = console.buffer(&lua)?;
        let bytes = buffer.as_bytes();
        assert_eq!(bytes.len(), BYTE_LIMIT);
        assert!(bytes[..BYTE_LIMIT - 1].iter().all(|&byte| byte == b'y'));
        assert_eq!(bytes[BYTE_LIMIT - 1], b'\n');
        Ok(())
    }
}
