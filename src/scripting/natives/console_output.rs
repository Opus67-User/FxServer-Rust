use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

use mlua::{Lua, LuaString, MultiValue, Value};

use crate::scripting::natives::references::{References, RetainedReference};

const RECORD_LIMIT: usize = 1500;
const BYTE_LIMIT: usize = 1024 * 1024;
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
                    crate::console::error!("Console listener failed: {error:#}");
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
