mod arguments;
mod convars;
mod passwords;
mod resource_files;
mod resources;
mod runtime;

use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use mlua::Lua;

use super::ScriptResources;

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: Rc<ScriptResources>,
    variables: Rc<HashMap<String, String>>,
    write_permissions: Rc<BTreeMap<String, Vec<String>>>,
) -> mlua::Result<()> {
    let globals = lua.globals();
    runtime::register(lua, &globals)?;
    convars::register(lua, &globals, variables)?;
    passwords::register(lua, &globals)?;
    resources::register(lua, &globals, resource, Rc::clone(&resources))?;
    resource_files::register(lua, &globals, resource, resources, write_permissions)
}
