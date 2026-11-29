mod resources;
mod runtime;

use std::rc::Rc;

use mlua::Lua;

use super::ScriptResources;

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;
    resources::register(lua, &globals, resource, resources)
}
