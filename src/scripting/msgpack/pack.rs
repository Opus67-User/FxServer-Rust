use mlua::{Lua, MultiValue, Table};

use crate::scripting::{library, messagepack};

pub(super) fn register(lua: &Lua, module: &Table) -> mlua::Result<()> {
    for (name, array) in [("pack", false), ("pack_args", true)] {
        module.raw_set(
            name,
            lua.create_function(move |lua, args: MultiValue| {
                let bytes = messagepack::pack_resource(lua, args, array)
                    .map_err(|error| library::located(lua, error))?;
                lua.create_string(bytes)
            })?,
        )?;
    }
    messagepack::packer::register(lua, module)
}
