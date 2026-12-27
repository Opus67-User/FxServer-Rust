use std::fmt;

use mlua::{Error, Function, Lua, LuaString, Table, Value};
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, Visitor, value::MapAccessDeserializer},
};

use super::arguments::c_string;
use crate::scripting::{MAX_BUFFER_BYTES, script_host};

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

fn append_running(trace: &mut Vec<u8>) -> mlua::Result<()> {
    script_host::walk_stack(|frames| raw_frames(frames, trace))
}

pub(in crate::scripting) fn current() -> mlua::Result<String> {
    script_host::recovering();
    let mut trace = Vec::new();
    append_running(&mut trace)?;
    Ok(String::from_utf8_lossy(c_string(&trace)).into_owned())
}

fn invalid_frame() -> Error {
    Error::runtime("Execution of native 00000000d70c3bca in script host failed: bad cast")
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
    let length_slot = super::arguments::scalar_argument(lua, 0xd70c_3bca)?;
    let raw = lua.create_function(move |lua, (bytes, length): (Option<LuaString>, Value)| {
        if script_host::recovering() && bytes.is_some() {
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
        append_running(&mut trace)?;
        lua.create_string(c_string(&trace)).map(Some)
    })?;
    let named: Function = crate::scripting::builtin::load!(
        lua,
        "Stack trace native",
        "local raw, pack = ...; return function(frames) local data = pack(frames) return raw(data, #data) end"
    )?
    .call((
        &raw,
        globals
            .raw_get::<Table>("msgpack")?
            .raw_get::<Function>("pack")?,
    ))?;
    globals.raw_set("FormatStackTrace", named)?;
    Ok(raw)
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
