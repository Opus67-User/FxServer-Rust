use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, c_char, c_int},
    fmt,
};

use mlua::{Error, Function, Lua, LuaString, Table, Thread, Value, ffi};
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, Visitor, value::MapAccessDeserializer},
};

use super::arguments::c_string;
use crate::scripting::MAX_BUFFER_BYTES;

#[derive(Default)]
struct Suppressed(Cell<bool>);

thread_local! {
    static CALLERS: RefCell<Vec<(Lua, Thread)>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct ActiveCall;

impl Drop for ActiveCall {
    fn drop(&mut self) {
        let caller = CALLERS.with_borrow_mut(Vec::pop);
        drop(caller);
    }
}

pub(super) fn enter_call(lua: &Lua) -> ActiveCall {
    let caller = (lua.clone(), lua.current_thread());
    CALLERS.with_borrow_mut(|callers| callers.push(caller));
    ActiveCall
}

struct Line {
    name: Vec<u8>,
    file: Vec<u8>,
    number: i32,
}

unsafe fn text(pointer: *const c_char) -> Option<Vec<u8>> {
    (!pointer.is_null()).then(|| unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec())
}

fn script_lines(lua: &Lua, thread: &Thread) -> mlua::Result<Vec<Line>> {
    let mut lines = Vec::new();
    unsafe {
        lua.exec_raw::<()>(thread, |state| {
            let thread = ffi::lua_tothread(state, 1);
            let mut frame: ffi::lua_Debug = std::mem::zeroed();
            let mut level: c_int = 0;
            while ffi::lua_getstack(thread, level, &mut frame) != 0 {
                level += 1;
                ffi::lua_getinfo(thread, c"nSl".as_ptr(), &mut frame);
                let Some(source) = text(frame.source) else {
                    continue;
                };
                if let Some(file) = source.strip_prefix(b"@")
                    && !file.starts_with(b"citizen:/")
                {
                    lines.push(Line {
                        name: text(frame.name).unwrap_or_else(|| b"[global chunk]".to_vec()),
                        file: file.to_vec(),
                        number: frame.currentline,
                    });
                }
            }
            ffi::lua_settop(state, 0);
        })?;
    }
    Ok(lines)
}

pub(in crate::scripting) fn reset(lua: &Lua) {
    if let Some(state) = lua.app_data_ref::<Suppressed>() {
        state.0.set(false);
    }
}

fn suppress(lua: &Lua) -> bool {
    lua.app_data_ref::<Suppressed>()
        .expect("script stack trace scope")
        .0
        .replace(true)
}

#[derive(Default)]
struct Text(Vec<u8>);

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TextVisitor;

        impl Visitor<'_> for TextVisitor {
            type Value = Text;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a MessagePack string")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Text, E> {
                self.visit_bytes(value.as_bytes())
            }

            fn visit_bytes<E: serde::de::Error>(self, value: &[u8]) -> Result<Text, E> {
                Ok(Text(value.to_vec()))
            }
        }

        deserializer.deserialize_str(TextVisitor)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Frame {
    name: Text,
    file: Text,
    sourcefile: Text,
    line: i32,
}

struct FrameMap(Frame);

impl<'de> Deserialize<'de> for FrameMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FrameVisitor;

        impl<'de> Visitor<'de> for FrameVisitor {
            type Value = FrameMap;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a stack frame map")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<FrameMap, M::Error> {
                Frame::deserialize(MapAccessDeserializer::new(map)).map(FrameMap)
            }
        }

        deserializer.deserialize_map(FrameVisitor)
    }
}

fn append_frame(
    trace: &mut Vec<u8>,
    name: &[u8],
    file: &[u8],
    sourcefile: &[u8],
    line: i32,
) -> mlua::Result<()> {
    let frame_bound = name.len() + file.len() + sourcefile.len() + 32;
    if trace.len() + frame_bound > MAX_BUFFER_BYTES {
        return Err(Error::runtime("stack trace exceeds the Lua memory limit"));
    }
    trace.extend_from_slice(b"^3> ");
    trace.extend_from_slice(name);
    trace.extend_from_slice(b"^7 (^5");
    trace.extend_from_slice(file);
    trace.extend_from_slice(b"^7");
    if !sourcefile.is_empty() {
        trace.extend_from_slice(b" <- ");
        trace.extend_from_slice(sourcefile);
    }
    trace.push(b':');
    trace.extend_from_slice(line.to_string().as_bytes());
    trace.extend_from_slice(b")\n");
    Ok(())
}

impl Frame {
    fn append(&self, trace: &mut Vec<u8>) -> mlua::Result<()> {
        append_frame(
            trace,
            &self.name.0,
            &self.file.0,
            &self.sourcefile.0,
            self.line,
        )
    }
}

fn format_trace(lua: &Lua, mut trace: Vec<u8>) -> mlua::Result<LuaString> {
    for level in 0.. {
        let Some(result) = lua.inspect_stack(level, |frame| {
            let source = frame.source();
            let Some(file) = source
                .source
                .as_deref()
                .and_then(|path| path.strip_prefix('@'))
            else {
                return Ok(());
            };
            if file.starts_with("citizen:/") {
                return Ok(());
            }
            let names = frame.names();
            let name = names.name.as_deref().unwrap_or("[global chunk]");
            let line = frame.current_line().map_or(-1, |line| line as i32);
            append_frame(&mut trace, name.as_bytes(), file.as_bytes(), b"", line)
        }) else {
            break;
        };
        result?;
    }
    let mut seen = vec![lua.globals().to_pointer()];
    let callers = CALLERS.with_borrow(Vec::clone);
    for (caller, thread) in callers.iter().rev() {
        let globals = caller.globals().to_pointer();
        if seen.contains(&globals) {
            continue;
        }
        seen.push(globals);
        for line in script_lines(caller, thread)? {
            append_frame(&mut trace, &line.name, &line.file, b"", line.number)?;
        }
    }
    lua.create_string(c_string(&trace))
}

fn invalid_frame() -> Error {
    Error::runtime("Execution of native 00000000d70c3bca in script host failed: bad cast")
}

fn lua_text(table: &Table, field: &str) -> mlua::Result<Text> {
    match table.raw_get::<Value>(field)? {
        Value::Nil => Ok(Text::default()),
        Value::String(value) => Ok(Text(value.as_bytes().to_vec())),
        _ => Err(invalid_frame()),
    }
}

fn array_len(table: &Table) -> mlua::Result<Option<usize>> {
    let len = table.raw_len();
    let mut keys = 0;
    for pair in table.pairs::<Value, Value>() {
        if !matches!(pair?, (Value::Integer(index), _) if index > 0 && index as usize <= len) {
            return Ok(None);
        }
        keys += 1;
    }
    Ok((keys == len).then_some(len))
}

fn named_frames(data: Value, trace: &mut Vec<u8>) -> mlua::Result<()> {
    let Value::Table(frames) = data else {
        return Ok(());
    };
    let Some(len) = array_len(&frames)? else {
        return Ok(());
    };
    for index in 1..=len {
        let frame = frames.raw_get::<Value>(index)?;
        let Value::Table(frame) = frame else {
            return Err(invalid_frame());
        };
        if array_len(&frame)?.is_some() {
            return Err(invalid_frame());
        }
        let line = match frame.raw_get::<Value>("line")? {
            Value::Nil => 0,
            Value::Integer(value) => i32::try_from(value).map_err(|_| invalid_frame())?,
            _ => return Err(invalid_frame()),
        };
        Frame {
            name: lua_text(&frame, "name")?,
            file: lua_text(&frame, "file")?,
            sourcefile: lua_text(&frame, "sourcefile")?,
            line,
        }
        .append(trace)?;
    }
    Ok(())
}

fn raw_frames(bytes: &[u8], trace: &mut Vec<u8>) -> mlua::Result<()> {
    if matches!(bytes.first(), Some(0x90..=0x9f | 0xdc | 0xdd)) {
        let frames: Vec<FrameMap> = rmp_serde::from_slice(bytes).map_err(decode_error)?;
        for FrameMap(frame) in frames {
            frame.append(trace)?;
        }
    } else {
        rmp_serde::from_slice::<IgnoredAny>(bytes).map_err(decode_error)?;
    }
    Ok(())
}

fn decode_error(error: rmp_serde::decode::Error) -> Error {
    use rmp_serde::decode::Error::{InvalidDataRead, InvalidMarkerRead};
    match error {
        InvalidMarkerRead(error) | InvalidDataRead(error)
            if error.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            Error::runtime(
                "Execution of native 00000000d70c3bca in script host failed: insufficient bytes",
            )
        }
        _ => invalid_frame(),
    }
}

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<Function> {
    lua.set_app_data(Suppressed::default());
    let named = lua.create_function(|lua, frames: Value| {
        if suppress(lua) {
            return Ok(None);
        }
        let mut trace = Vec::new();
        named_frames(frames, &mut trace)?;
        format_trace(lua, trace).map(Some)
    })?;
    let wrapper: Function = lua
        .load(
            r#"
local native = ...
return function(frames)
    local trace = native(frames)
    return trace
end
"#,
        )
        .set_name("@FormatStackTrace.lua")
        .call(named)?;
    globals.raw_set("FormatStackTrace", wrapper)?;

    let length_slot = super::arguments::scalar_argument(lua, 0xd70c_3bca)?;
    lua.create_function(move |lua, (bytes, length): (Option<LuaString>, Value)| {
        if suppress(lua) && bytes.is_some() {
            return Ok(None);
        }
        let mut trace = Vec::new();
        if let Some(bytes) = bytes {
            let length = length_slot.call::<i32>(length)? as u32 as usize;
            let bytes = bytes.as_bytes();
            let payload = bytes.get(..length).ok_or_else(|| {
                Error::runtime("native 00000000d70c3bca: trace length exceeds buffer")
            })?;
            raw_frames(payload, &mut trace)?;
        }
        format_trace(lua, trace).map(Some)
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::{Context, Result};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    #[test]
    fn startup_stack_trace_matches_stock() -> Result<()> {
        let config_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/format-stack-parity.toml");
        let config = ServerConfig::load(&config_path)?;
        let catalog = ResourceCatalog::discover(&config.resources_dir)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resource = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("stack trace probe resource")?;
        let actual: Vec<String> = resource
            .test_lua()
            .globals()
            .get("format_stack_observations")?;
        let expected = include_str!("../../../tests/fixtures/format-stack-stock.txt").lines();
        assert_eq!(actual, expected.collect::<Vec<_>>());
        Ok(())
    }
}
