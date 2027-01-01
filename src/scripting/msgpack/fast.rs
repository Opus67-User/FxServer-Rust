use std::{cell::Cell, ffi::c_int};

use mlua::{Function, LightUserData, Lua, Result, Table, Value, ffi};

use super::{extensions, options::Options};
use crate::scripting::{library, messagepack};

unsafe extern "C-unwind" {
    fn fxserver_msgpack_pack(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_msgpack_unpack(state: *mut ffi::lua_State) -> c_int;
}

pub(in crate::scripting) const WRAPPERS: [ffi::lua_CFunction; 2] =
    [fxserver_msgpack_pack, fxserver_msgpack_unpack];

const UNPACK: &str = "msgpack.unpack";

struct PlainValues(Box<Cell<c_int>>);

pub(super) fn register(lua: &Lua) {
    lua.set_app_data(PlainValues(Box::new(Cell::new(1))));
}

pub(super) fn update(lua: &Lua) {
    let tables = extensions::registry(lua)
        .and_then(|registry| registry.raw_get::<Value>("table"))
        .is_ok_and(|extension| extension.is_nil());
    let plain = tables && Options::current(lua) == Options::default();
    if let Some(flag) = lua.app_data_ref::<PlainValues>() {
        flag.0.set(c_int::from(plain));
    }
}

pub(super) fn install(lua: &Lua, module: &Table) -> Result<()> {
    let flag = {
        let flag = lua.app_data_ref::<PlainValues>().expect("codec flag");
        LightUserData(flag.0.as_ptr().cast())
    };
    let functions: [(&str, bool, unsafe extern "C-unwind" fn(_) -> _); 3] = [
        ("pack", false, fxserver_msgpack_pack),
        ("pack_args", true, fxserver_msgpack_pack),
        ("unpack", false, fxserver_msgpack_unpack),
    ];
    let nested = lua.create_function(|lua, (value, depth): (Value, usize)| {
        let bytes = messagepack::pack_nested(lua, value, depth)
            .map_err(|error| library::located(lua, error))?;
        lua.create_string(bytes)
    })?;
    for (name, array, function) in functions {
        let general = module.raw_get::<Function>(name)?;
        let direct: Function = unsafe {
            lua.exec_raw((general, flag, array, &nested), |state| {
                for key in [c"__pack", c"__ext", c"__cfx_functionReference"] {
                    ffi::lua_pushstring(state, key.as_ptr());
                }
                ffi::lua_pushcclosure(state, function, 7);
            })?
        };
        if name == "unpack" {
            lua.set_named_registry_value(UNPACK, &direct)?;
        }
        module.raw_set(name, direct)?;
    }
    Ok(())
}

fn holds_table(bytes: &[u8]) -> bool {
    matches!(bytes, [0x80..=0x9f | 0xdc..=0xdf, ..])
}

pub(in crate::scripting) unsafe fn push_table(state: *mut ffi::lua_State, bytes: Vec<u8>) -> bool {
    if !holds_table(&bytes) {
        return false;
    }
    unsafe {
        ffi::lua_pushlstring(state, UNPACK.as_ptr().cast(), UNPACK.len());
        if ffi::lua_rawget(state, ffi::LUA_REGISTRYINDEX) != ffi::LUA_TFUNCTION {
            ffi::lua_pop(state, 1);
            return false;
        }
        ffi::lua_pushlstring(state, bytes.as_ptr().cast(), bytes.len());
        drop(bytes);
        if ffi::lua_pcall(state, 1, 1, 0) == ffi::LUA_OK {
            return true;
        }
        ffi::lua_pop(state, 1);
    }
    false
}

pub(in crate::scripting) fn unpack_table(lua: &Lua, bytes: &[u8]) -> Result<Option<Value>> {
    if !holds_table(bytes) {
        return Ok(None);
    }
    let Some(unpack) = lua.named_registry_value::<Option<Function>>(UNPACK)? else {
        return Ok(None);
    };
    Ok(unpack.call(lua.create_string(bytes)?).ok())
}
