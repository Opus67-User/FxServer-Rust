use mlua::{Function, Lua, Table, Value};

fn argument_factory(lua: &Lua, name: &str, source: &str) -> mlua::Result<Function> {
    if let Some(factory) = lua.named_registry_value::<Option<Function>>(name)? {
        return Ok(factory);
    }
    let factory = lua.load(source).set_name(name).into_function()?;
    lua.set_named_registry_value(name, &factory)?;
    Ok(factory)
}

pub(super) fn string_argument(lua: &Lua) -> mlua::Result<Function> {
    argument_factory(
        lua,
        "Native string argument",
        r#"
local stringify = tostring

return function(value)
    if value == 0 or not value then return nil end
    return stringify(value)
end
"#,
    )?
    .call(())
}

pub(super) fn c_string(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

pub(super) fn scalar_argument(lua: &Lua, hash: u32) -> mlua::Result<Function> {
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
    let get_metafield = data_metafield(lua)?;

    argument_factory(
        lua,
        "Native scalar argument",
        r#"
local scalar_slot, get_metafield, prefix = ...
local kind, raw_field, fail = type, rawget, error

return function(value)
    if value == nil then return 0 end
    local slot = scalar_slot(value)
    if slot ~= nil then return slot end

    if kind(value) ~= "table" then
        fail(prefix .. "invalid lua type: " .. kind(value), 0)
    end

    slot = scalar_slot(raw_field(value, "__data"))
    if slot ~= nil then return slot end

    local data = get_metafield(value)
    if data == nil then fail(prefix .. "invalid table argument", 0) end
    if kind(data) == "function" then data = data(value) end

    slot = scalar_slot(data)
    if slot == nil then fail(prefix .. "invalid lua type in __data", 0) end
    return slot
end
"#,
    )?
    .call((scalar_slot, get_metafield, format!("native {hash:016x}: ")))
}

pub(super) fn data_metafield(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|_, table: Table| {
        table
            .metatable()
            .map(|metatable| metatable.raw_get::<Value>("__data"))
            .transpose()
    })
}
