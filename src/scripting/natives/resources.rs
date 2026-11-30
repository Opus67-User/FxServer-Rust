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
    let enumeration = Rc::clone(&resources);
    globals.raw_set(
        "GetResourceByFindIndex",
        lua.create_function(move |lua, index: Value| {
            let index = usize::try_from(scalar_slot(index, 0x3872_46b7)?).ok();
            index
                .and_then(|index| enumeration.snapshot_name(index))
                .map(|name| lua.create_string(name))
                .transpose()
        })?,
    )?;
    let metadata = Rc::clone(&resources);
    let known_resources = Rc::clone(&resources);
    let has_resource = lua.create_function(move |_, name: LuaString| {
        let name_bytes = name.as_bytes();
        let name = c_argument(&name_bytes);
        Ok(std::str::from_utf8(name)
            .ok()
            .is_some_and(|name| known_resources.manifests.contains_key(name)))
    })?;
    let get_count = lua.create_function(
        move |_, (name, key): (LuaString, LuaString)| -> mlua::Result<i32> {
            let name_bytes = name.as_bytes();
            let key_bytes = key.as_bytes();
            let name = c_argument(&name_bytes);
            let key = c_argument(&key_bytes);
            Ok(metadata
                .metadata(std::str::from_utf8(name).unwrap_or_default())
                .map_err(mlua::Error::external)?
                .and_then(|entries| entries.get(key).map(Vec::len))
                .unwrap_or_default() as i32)
        },
    )?;
    let get_value = lua.create_function(
        move |lua, (name, key, index): (LuaString, LuaString, Value)| {
            let name_bytes = name.as_bytes();
            let key_bytes = key.as_bytes();
            let name = c_argument(&name_bytes);
            let key = c_argument(&key_bytes);
            let index = scalar_slot(index, 0x964b_ab1d)?;
            if index < 0 {
                return Ok(None);
            }
            resources
                .metadata(std::str::from_utf8(name).unwrap_or_default())
                .map_err(mlua::Error::external)?
                .as_ref()
                .and_then(|entries| entries.get(key))
                .and_then(|entries| entries.get(index as usize))
                .map(|value| lua.create_string(value))
                .transpose()
        },
    )?;
    let wrappers = lua
        .load(
            r#"
local as_string, fail = tostring, error
local has_resource, get_count, get_value = ...
local function check_resource(name, hash)
    if name == nil or name == 0 then
        fail('native ' .. hash .. ': Argument at index 0 was null.', 0)
    end
    return as_string(name)
end
return function(name, key)
    name = check_resource(name, '000000000776e864')
    if not has_resource(name) then return 0 end
    if key == nil or key == 0 then
        fail('native 000000000776e864: Argument at index 1 was null.', 0)
    end
    return get_count(name, as_string(key))
end, function(name, key, index)
    name = check_resource(name, '00000000964bab1d')
    if not has_resource(name) then return nil end
    if key == nil or key == 0 then
        fail('native 00000000964bab1d: Argument at index 1 was null.', 0)
    end
    return get_value(name, as_string(key), index)
end
"#,
        )
        .set_name("ResourceMetadataWrappers")
        .call::<(Function, Function)>((has_resource, get_count, get_value))?;
    globals.raw_set("GetNumResourceMetadata", wrappers.0)?;
    globals.raw_set("GetResourceMetadata", wrappers.1)?;
    Ok(())
}

fn c_argument(value: &[u8]) -> &[u8] {
    value.split(|byte| *byte == 0).next().unwrap_or_default()
}
