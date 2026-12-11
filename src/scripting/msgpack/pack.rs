use mlua::{Lua, MultiValue, Table};

use crate::scripting::messagepack;

pub(super) fn register(lua: &Lua, module: &Table) -> mlua::Result<()> {
    module.set(
        "pack",
        lua.create_function(|lua, args: MultiValue| {
            let bytes = messagepack::pack_resource(lua, args)?;
            lua.create_string(bytes)
        })?,
    )
}
