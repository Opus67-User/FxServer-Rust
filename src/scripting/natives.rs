mod arguments;
mod convars;
mod resources;
mod runtime;

use std::{collections::HashMap, rc::Rc};

use mlua::Lua;

use super::ScriptResources;

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    variables: Rc<HashMap<String, String>>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;
    convars::register(lua, &globals, variables)?;
    resources::register(lua, &globals, resource, resources)
}
