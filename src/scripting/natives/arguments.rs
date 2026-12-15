use mlua::{Error, Function, Lua, LuaString, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn fxserver_new_string_getter(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

pub(super) fn string_getter(lua: &Lua) -> mlua::Result<Function> {
    unsafe { lua.create_c_function(fxserver_new_string_getter) }
}

fn argument_factory(
    lua: &Lua,
    name: &str,
    create: impl FnOnce(&Lua) -> mlua::Result<Function>,
) -> mlua::Result<Function> {
    if let Some(factory) = lua.named_registry_value::<Option<Function>>(name)? {
        return Ok(factory);
    }
    let factory = create(lua)?;
    lua.set_named_registry_value(name, &factory)?;
    Ok(factory)
}

pub(super) fn string_argument(lua: &Lua) -> mlua::Result<Function> {
    argument_factory(lua, "Native string argument", |lua| {
        crate::scripting::builtin::load!(
            lua,
            "Native string argument",
            r#"
local stringify = tostring

return function(value)
    if value == 0 or not value then return nil end
    return stringify(value)
end
"#
        )?
        .call(())
    })
}

pub(super) fn null_argument_message(hash: i64, index: usize) -> String {
    format!("native {hash:016x}: Argument at index {index} was null.")
}

pub(super) fn required_string(
    value: Option<LuaString>,
    hash: i64,
    index: usize,
) -> mlua::Result<LuaString> {
    value.ok_or_else(|| Error::runtime(null_argument_message(hash, index)))
}

pub(super) fn convert_string(
    convert: &Function,
    value: Value,
    hash: u32,
    index: usize,
) -> mlua::Result<LuaString> {
    required_string(convert.call(value)?, i64::from(hash), index)
}

pub(super) fn c_string(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

pub(super) fn scalar_argument(lua: &Lua, hash: u32) -> mlua::Result<Function> {
    argument_factory(lua, "Native scalar argument", scalar_factory)?.call(i64::from(hash))
}

fn scalar_factory(lua: &Lua) -> mlua::Result<Function> {
    let scalar_slot = lua.create_function(|_, value: Value| {
        Ok(match value {
            Value::Boolean(false) => Some(0),
            Value::Boolean(true) => Some(1),
            Value::Integer(value) => Some(value as i32),
            Value::Number(value) => Some((value as f32).to_bits() as i32),
            Value::String(_) => Some(0x7fed_cafe),
            _ => None,
        })
    })?;
    crate::scripting::builtin::load!(
        lua,
        "Native scalar argument",
        include_str!("scalar_argument.lua")
    )?
    .call((scalar_slot, data_metafield(lua)?))
}

pub(super) fn data_metafield(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|_, table: Table| {
        table
            .metatable()
            .map(|metatable| metatable.raw_get::<Value>("__data"))
            .transpose()
    })
}
