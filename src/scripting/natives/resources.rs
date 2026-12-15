use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, ffi};

unsafe extern "C-unwind" {
    fn fxserver_new_resource_state(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

use crate::{
    config::{SharedStartupState, StartupState},
    scripting::{ResourceState, ScriptResources},
};

use super::arguments::{c_string, required_string, scalar_argument, string_argument};

pub(super) const START_RESOURCE: i64 = 0x29b4_40dc;
pub(super) const STOP_RESOURCE: i64 = 0x2178_3161;
pub(super) const TICK_HASH: i64 = 0xb88a_73ad;

pub(super) fn register_lifecycle(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: &ScriptResources,
) -> mlua::Result<[(i64, Function); 2]> {
    let dispatch = |hash, name, running| -> mlua::Result<(i64, Function)> {
        let owner = resource.to_owned();
        let lifecycle = resources.lifecycle.borrow().clone();
        let raw = lua.create_function(move |_, input: Option<LuaString>| {
            let input = required_string(input, hash, 0)?;
            let bytes = input.as_bytes();
            let success = std::str::from_utf8(c_string(&bytes))
                .ok()
                .zip(lifecycle.upgrade())
                .is_some_and(|(target, lifecycle)| lifecycle.set_running(&owner, target, running));
            Ok(i32::from(success))
        })?;
        let named = lua
            .load("local raw, convert = ...; return function(name) local result = raw(convert(name)); if result == 0 then return false end; return result end")
            .set_name("Resource lifecycle native")
            .call::<Function>((&raw, string_argument(lua)?))?;
        globals.raw_set(name, named)?;
        Ok((hash, raw))
    };
    Ok([
        dispatch(START_RESOURCE, "StartResource", true)?,
        dispatch(STOP_RESOURCE, "StopResource", false)?,
    ])
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<Function> {
    let own_state = resources
        .exact(resource)
        .expect("registered resource")
        .status
        .bind_own_lua_slot(lua)?;
    let states = Rc::clone(&resources);
    let get_state =
        lua.create_function(move |_, name: LuaString| {
            let registry = states.registry.borrow();
            let state = std::str::from_utf8(c_string(&name.as_bytes())).map_or("missing", |name| {
                match registry.find(name) {
                    Some((_, resource)) => resource.status.state.get().as_str(),
                    None if registry.retired_providers.contains_key(name) => "uninitialized",
                    None => "missing",
                }
            });
            Ok(state)
        })?;

    let enumeration = Rc::clone(&resources);
    globals.raw_set(
        "GetNumResources",
        lua.create_function(move |_, ()| Ok(enumeration.snapshot_count()))?,
    )?;
    let by_index = lua.create_function(move |lua, index: i32| {
        usize::try_from(index)
            .ok()
            .and_then(|index| resources.snapshot_name(index))
            .map(|name| lua.create_string(name.as_bytes()))
            .transpose()
    })?;

    let (get_state, by_index, get_name, get_state_by_text) = lua
        .load(
            r#"
local own_name, own_state, get_state, by_index, index_argument = ...
local as_string, fail, number_kind = tostring, error, math.type

local function get_state_by_text(name)
    if name == own_name then
        return own_state[1]
    end
    return get_state(name)
end

return function(name)
    if not name or name == 0 then
        fail("native 000000004039b485: Argument at index 0 was null.", 0)
    end

    return get_state_by_text(as_string(name))
end, function(index)
    if number_kind(index) ~= "integer" or index < -2147483648 or index > 2147483647 then
        index = index_argument(index)
    end
    if index < 0 then return nil end
    return by_index(index)
end, function()
    return own_name
end, get_state_by_text
"#,
        )
        .set_name("Resource natives")
        .call::<(Function, Function, Function, Function)>((
            resource,
            &own_state,
            get_state,
            by_index,
            scalar_argument(lua, 0x3872_46b7)?,
        ))?;
    let make_state = unsafe { lua.create_c_function(fxserver_new_resource_state)? };
    globals.raw_set(
        "GetResourceState",
        make_state.call::<Function>((get_state, resource, own_state))?,
    )?;
    globals.raw_set("GetCurrentResourceName", get_name)?;
    globals.raw_set("GetResourceByFindIndex", by_index)?;
    Ok(get_state_by_text)
}

pub(super) fn register_schedule_tick(
    lua: &Lua,
    globals: &Table,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
) -> mlua::Result<Function> {
    let monitoring = lua.create_function(move |_, ()| {
        Ok(StartupState::read(&state)
            .convar(b"monitorMode")
            .is_some_and(|value| value != b"0"))
    })?;
    let request = lua.create_function(move |_, name: LuaString| {
        if let Ok(name) = std::str::from_utf8(c_string(&name.as_bytes()))
            && let Some((_, resource)) = resources.find(name)
            && resource.status.state.get() != ResourceState::Stopped
            && !resource.status.tick_requested.replace(true)
            && let Some(registration) = resource.status.registration.borrow().as_ref()
        {
            registration.request();
        }
        Ok(())
    })?;
    let (named, raw): (Function, Function) = lua
        .load(
            r#"
local monitoring, request, convert = ...
local fail = error

local function schedule(name)
    if not monitoring() then
        if name == nil then
            fail("native 00000000b88a73ad: Argument at index 0 was null.", 0)
        end
        request(name)
    end
    return 0
end

return function(name)
    schedule(convert(name))
    return false
end, schedule
"#,
        )
        .set_name("ScheduleResourceTick")
        .call((monitoring, request, string_argument(lua)?))?;
    globals.raw_set("ScheduleResourceTick", named)?;
    Ok(raw)
}
