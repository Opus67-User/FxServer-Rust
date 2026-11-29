use std::rc::Rc;

use mlua::{Lua, LuaString, Table, Value};

use crate::scripting::ScriptResources;

use super::arguments::scalar_slot;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<()> {
    let resource = resource.to_owned();
    globals.raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |lua, ()| lua.create_string(&resource))?,
    )?;
    let states = Rc::clone(&resources);
    globals.raw_set(
        "GetResourceState",
        lua.create_function(move |_, name: LuaString| {
            let state = name
                .to_str()
                .ok()
                .and_then(|name| states.states.get(name.as_ref()))
                .map_or("missing", |state| state.get().as_str());
            Ok(state)
        })?,
    )?;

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
