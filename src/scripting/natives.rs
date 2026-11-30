mod arguments;
mod convars;
mod passwords;
mod resource_files;
mod resources;
mod runtime;

use std::{collections::BTreeMap, rc::Rc};

use mlua::Lua;

use super::ScriptResources;
use crate::config::SharedStartupState;

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    state: SharedStartupState,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;
    convars::register(lua, &globals, state)?;
    passwords::register(lua, &globals)?;
    resources::register(lua, &globals, resource, Rc::clone(&resources))?;
    resource_files::register(lua, &globals, resource, resources, write_permissions)
}
