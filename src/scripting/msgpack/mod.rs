mod pack;
mod unpack;

use mlua::{Lua, Result};

pub(super) fn register(lua: &Lua) -> Result<()> {
    let module = lua.create_table()?;
    pack::register(lua, &module)?;
    unpack::register(lua, &module)?;
    lua.globals().raw_set("msgpack", module)
}
