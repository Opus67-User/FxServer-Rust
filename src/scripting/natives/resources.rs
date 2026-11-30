use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table};

use crate::scripting::ScriptResources;

use super::arguments::{c_string, scalar_argument};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<()> {
    let resource_name = resource.to_owned();
    globals.raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |lua, ()| lua.create_string(&resource_name))?,
    )?;

    let own_state = resources.entries[resource].status.bind_own_lua_slot(lua)?;
    let states = Rc::clone(&resources);
    let get_state = lua.create_function(move |_, name: LuaString| {
        let state = std::str::from_utf8(c_string(&name.as_bytes()))
            .ok()
            .and_then(|name| states.find(name))
            .map_or("missing", |(_, resource)| {
                resource.status.state.get().as_str()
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
            .map(|name| lua.create_string(name))
            .transpose()
    })?;

    let (get_state, by_index) = lua
        .load(
            r#"
local own_name, own_state, get_state, by_index, index_argument = ...
local as_string, fail = tostring, error

return function(name)
    if not name or name == 0 then
        fail("native 000000004039b485: Argument at index 0 was null.", 0)
    end

    name = as_string(name)
    if name == own_name then
        return own_state[1]
    end
    return get_state(name)
end, function(index)
    return by_index(index_argument(index))
end
"#,
        )
        .set_name("Resource natives")
        .call::<(Function, Function)>((
            resource,
            own_state,
            get_state,
            by_index,
            scalar_argument(lua, 0x3872_46b7)?,
        ))?;
    globals.raw_set("GetResourceState", get_state)?;
    globals.raw_set("GetResourceByFindIndex", by_index)
}
