use mlua::{Error, Function, Lua, LuaString, Table};
use serde_json::Value;

use super::arguments::{c_string, string_argument};

pub(super) const HASH: i64 = 0x9089_2ded;

pub(super) fn register(lua: &Lua, globals: &Table, resource: &str) -> mlua::Result<Function> {
    let resource = resource.to_owned();
    let raw = lua.create_function(move |_, input: Option<LuaString>| {
        let input = input.ok_or_else(|| {
            Error::RuntimeError(format!("native {HASH:016x}: Argument at index 0 was null."))
        })?;
        let bytes = input.as_bytes();
        let data = String::from_utf8_lossy(c_string(&bytes));
        match serde_json::from_str::<Value>(data.strip_prefix('\u{feff}').unwrap_or(&data)) {
            Ok(payload) => crate::structured_trace::script_event(&resource, payload),
            Err(error) => eprintln!("PRINT_STRUCTURED_TRACE failed: {error}"),
        }
        Ok(false)
    })?;
    let named = lua
        .load("local raw, convert = ...; return function(input) return raw(convert(input)) end")
        .set_name("Structured trace native")
        .call::<Function>((&raw, string_argument(lua)?))?;
    globals.raw_set("PrintStructuredTrace", named)?;
    Ok(raw)
}
