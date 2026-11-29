use mlua::Lua;

pub(super) fn register(lua: &Lua, resource: &str) -> mlua::Result<()> {
    let resource = resource.to_owned();
    lua.globals().raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |lua, ()| lua.create_string(&resource))?,
    )
}
