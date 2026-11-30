use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};

use crate::scripting::ScriptResources;

use super::arguments::scalar_slot;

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

    // A resource can read its own state directly in Lua. Lifecycle transitions
    // update this slot, and reads of other resources use the shared registry.
    let own_state = resources.states[resource].bind_own_lua_slot(lua)?;
    let states = Rc::clone(&resources);
    let lookup = lua.create_function(move |_, name: LuaString| {
        let name = name.as_bytes();
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        Ok(std::str::from_utf8(name)
            .ok()
            .and_then(|name| states.states.get(name))
            .map_or("missing", |status| status.state.get().as_str()))
    })?;
    let get_resource_state = lua
        .load(
            r#"
local own_name, own_state, lookup = ...
local as_string, fail = tostring, error

return function(name)
    if not name or name == 0 then
        fail("native 000000004039b485: Argument at index 0 was null.", 0)
    end

    name = as_string(name)
    if name == own_name then
        return own_state[1]
    end
    return lookup(name)
end
"#,
        )
        .set_name("GetResourceState")
        .call::<Function>((resource, own_state, lookup))?;
    globals.raw_set("GetResourceState", get_resource_state)?;

    let enumeration = Rc::clone(&resources);
    globals.raw_set(
        "GetNumResources",
        lua.create_function(move |_, ()| Ok(enumeration.snapshot_count()))?,
    )?;
    globals.raw_set(
        "GetResourceByFindIndex",
        lua.create_function(move |lua, index: Value| {
            let index = usize::try_from(scalar_slot(index, 0x3872_46b7)?).ok();
            index
                .and_then(|index| resources.snapshot_name(index))
                .map(|name| lua.create_string(name))
                .transpose()
        })?,
    )?;
    Ok(())
}
