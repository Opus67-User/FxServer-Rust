use mlua::{Lua, Table, Value};

use super::arguments::{c_string, string_argument};
use crate::config::{SharedStartupState, StartupState};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    state: &SharedStartupState,
) -> mlua::Result<()> {
    let owner = resource.to_owned();
    let recorder = state.clone();
    let argument = string_argument(lua)?;
    globals.raw_set(
        "ProfilerEnterScope",
        lua.create_function(move |_, name: Value| {
            if let Some(name) = argument.call::<Option<mlua::LuaString>>(name)? {
                let bytes = name.as_bytes();
                let name = String::from_utf8_lossy(c_string(&bytes));
                StartupState::write(&recorder).profiler.enter(&owner, &name);
            }
            Ok(false)
        })?,
    )?;
    let owner = resource.to_owned();
    let recorder = state.clone();
    globals.raw_set(
        "ProfilerExitScope",
        lua.create_function(move |_, ()| {
            StartupState::write(&recorder).profiler.exit(&owner);
            Ok(false)
        })?,
    )?;
    let recorder = state.clone();
    globals.raw_set(
        "ProfilerIsRecording",
        lua.create_function(move |_, ()| {
            Ok(if StartupState::read(&recorder).profiler.recording() {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )
}
