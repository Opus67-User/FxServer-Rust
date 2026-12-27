pub(super) mod extensions;
pub(super) mod fast;
pub(super) mod options;
mod pack;
mod unpack;

use mlua::{Function, Lua, Result};

pub(super) const SENTINEL: &str = "msgpack.null";

pub(super) fn null(lua: &Lua) -> Result<Function> {
    lua.named_registry_value(SENTINEL)
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let module = lua.create_table()?;
    module.raw_set("_NAME", "luamsgpack-c")?;
    module.raw_set("_VERSION", "luamsgpack-c 1.2.5")?;
    module.raw_set("_COPYRIGHT", "Copyright (C) 2021, Gottfried Leibniz")?;
    module.raw_set("_DESCRIPTION", "msgpack-c bindings for Lua")?;
    module.raw_set("safe", lua.create_function(|_, ()| Ok(false))?)?;
    let sentinel = lua.create_function(|lua, ()| null(lua))?;
    lua.set_named_registry_value(SENTINEL, &sentinel)?;
    module.raw_set("null", &sentinel)?;
    module.raw_set("sentinel", sentinel)?;
    fast::register(lua);
    options::register(lua, &module)?;
    extensions::register(lua, &module)?;
    pack::register(lua, &module)?;
    unpack::register(lua, &module)?;
    fast::install(lua, &module)?;
    lua.globals().raw_set("msgpack", module)
}

#[cfg(test)]
mod tests;
