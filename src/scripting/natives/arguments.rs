use std::{ffi::c_int, rc::Rc};

use mlua::{Error, Function, Lua, LuaString, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn fxserver_new_string_getter(state: *mut ffi::lua_State) -> c_int;
    fn lua_isplainstring(state: *mut ffi::lua_State, index: c_int) -> c_int;
}

pub(super) unsafe fn plain_word(state: *mut ffi::lua_State, index: c_int) -> Option<i32> {
    unsafe {
        match ffi::lua_type(state, index) {
            ffi::LUA_TNONE | ffi::LUA_TNIL => Some(0),
            ffi::LUA_TBOOLEAN => Some(ffi::lua_toboolean(state, index)),
            ffi::LUA_TNUMBER if ffi::lua_isinteger(state, index) != 0 => {
                Some(ffi::lua_tointeger(state, index) as i32)
            }
            _ => None,
        }
    }
}

pub(super) unsafe fn plain_text<'a>(state: *mut ffi::lua_State, index: c_int) -> Option<&'a [u8]> {
    unsafe {
        if lua_isplainstring(state, index) == 0 {
            return None;
        }
        let mut size = 0;
        let text = ffi::lua_tolstring(state, index, &mut size);
        Some(std::slice::from_raw_parts(text.cast(), size))
    }
}

pub(super) fn string_getter(lua: &Lua) -> mlua::Result<Function> {
    unsafe { lua.create_c_function(fxserver_new_string_getter) }
}

pub(super) fn argument_factory(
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
    if let Value::String(text) = value {
        return Ok(text);
    }
    required_string(convert.call(value)?, i64::from(hash), index)
}

pub(super) fn sized_buffer<'a>(
    data: &'a [u8],
    length: &Value,
    convert: &Function,
    hash: u32,
    index: usize,
) -> mlua::Result<&'a [u8]> {
    let length = match length {
        Value::Integer(length) => *length as u64,
        length => u64::from(convert.call::<i32>(length)? as u32),
    };
    usize::try_from(length)
        .ok()
        .and_then(|end| data.get(..end))
        .ok_or_else(|| {
            Error::runtime(format!(
                "native {hash:016x}: arg[{index}]: buffer length too large ({length} > {})",
                data.len()
            ))
        })
}

pub(super) fn c_string(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

pub(super) fn scalar_argument(lua: &Lua, hash: u32) -> mlua::Result<Function> {
    scalar_factory(lua)?.call(hash)
}

struct ScalarFallback(Rc<Function>);

#[derive(Clone)]
pub(super) struct ScalarArgument {
    hash: u32,
    convert: Rc<Function>,
}

impl ScalarArgument {
    pub(super) fn new(lua: &Lua, hash: u32) -> mlua::Result<Self> {
        if let Some(fallback) = lua.app_data_ref::<ScalarFallback>() {
            return Ok(Self {
                hash,
                convert: Rc::clone(&fallback.0),
            });
        }
        let convert = Rc::new(scalar_factory(lua)?.call::<Function>(())?);
        lua.set_app_data(ScalarFallback(Rc::clone(&convert)));
        Ok(Self { hash, convert })
    }

    pub(super) fn invalid_entity(&self, handle: i32) -> Error {
        Error::runtime(format!(
            "native {:016x}: Tried to access invalid entity: {handle}",
            self.hash
        ))
    }

    pub(super) fn word(&self, value: Value) -> mlua::Result<i32> {
        if matches!(value, Value::Nil) {
            return Ok(0);
        }
        match scalar_slot(&value) {
            Some(word) => Ok(word),
            None => self.convert.call((value, self.hash)),
        }
    }
}

fn scalar_slot(value: &Value) -> Option<i32> {
    match value {
        Value::Boolean(value) => Some(i32::from(*value)),
        Value::Integer(value) => Some(*value as i32),
        Value::Number(value) => Some((*value as f32).to_bits() as i32),
        Value::String(_) => Some(0x7fed_cafe),
        _ => None,
    }
}

fn scalar_factory(lua: &Lua) -> mlua::Result<Function> {
    argument_factory(lua, "Native scalar argument", |lua| {
        let scalar_slot = lua.create_function(|_, value: Value| Ok(scalar_slot(&value)))?;
        crate::scripting::builtin::load!(
            lua,
            "Native scalar argument",
            include_str!("scalar_argument.lua")
        )?
        .call((scalar_slot, data_metafield(lua)?))
    })
}

pub(super) fn data_metafield(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|_, table: Table| {
        table
            .metatable()
            .map(|metatable| metatable.raw_get::<Value>("__data"))
            .transpose()
    })
}

#[test]
fn scalar_words_match_bound_lua_arguments_and_share_one_fallback_per_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let health = ScalarArgument::new(&lua, 0x8e32_22b7)?;
    let kind = ScalarArgument::new(&lua, 0x0b1b_d08d)?;
    assert!(Rc::ptr_eq(&health.convert, &kind.convert));
    let other = Lua::new();
    let other_health = ScalarArgument::new(&other, health.hash)?;
    assert!(!Rc::ptr_eq(&health.convert, &other_health.convert));
    let bound = scalar_argument(&lua, health.hash)?;
    for (value, expected) in [
        (Value::Nil, 0),
        (Value::Boolean(false), 0),
        (Value::Boolean(true), 1),
        (Value::Integer(0x1_8000_0001), i32::MIN + 1),
        (Value::Integer(-1), -1),
        (Value::Number(-0.0), i32::MIN),
        (Value::Number(1.0), 1.0_f32.to_bits() as i32),
        (Value::Number(1.25), 1.25_f32.to_bits() as i32),
        (
            Value::String(lua.create_string([0xff, 0, b'x'])?),
            0x7fed_cafe,
        ),
    ] {
        assert_eq!(bound.call::<i32>(value.clone())?, expected);
        assert_eq!(health.word(value)?, expected);
    }
    Ok(())
}
