mod runtime;

use std::rc::Rc;

use mlua::{Lua, LuaString};

use super::ResourceStates;

pub(super) fn register(lua: &Lua, resource: &str, states: Rc<ResourceStates>) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;

    let resource = resource.to_owned();
    globals.raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |lua, ()| lua.create_string(&resource))?,
    )?;
    globals.raw_set(
        "GetResourceState",
        lua.create_function(move |_, name: LuaString| {
            let state = name
                .to_str()
                .ok()
                .and_then(|name| states.get(name.as_ref()))
                .map_or("missing", |state| state.get().as_str());
            Ok(state)
        })?,
    )
}
