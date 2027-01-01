use std::{ffi::c_int, rc::Rc};

use mlua::{Function, Lua, Result, Value, ffi};

use super::super::arguments::{c_string, convert_string, plain_text, string_argument};
use super::StateBags;
use crate::scripting::{
    msgpack::fast::push_table,
    native_functions::{general, with_fast_path},
};

const LONGEST_FAST_TEXT: usize = 31;

enum Scalar {
    Nil,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text([u8; LONGEST_FAST_TEXT], usize),
}

impl Scalar {
    fn read(data: &[u8]) -> Option<Self> {
        Some(match *data {
            [0xc0] => Self::Nil,
            [0xc2] => Self::Boolean(false),
            [0xc3] => Self::Boolean(true),
            [small @ 0x00..=0x7f] => Self::Integer(small.into()),
            [0xcc, value] => Self::Integer(value.into()),
            [0xcd, ref bytes @ ..] => {
                Self::Integer(u16::from_be_bytes(bytes.try_into().ok()?).into())
            }
            [0xce, ref bytes @ ..] => {
                Self::Integer(u32::from_be_bytes(bytes.try_into().ok()?).into())
            }
            [0xcb, ref bytes @ ..] => Self::Number(f64::from_be_bytes(bytes.try_into().ok()?)),
            [tag @ 0xa0..=0xbf, ref text @ ..] if text.len() == usize::from(tag & 0x1f) => {
                let mut copy = [0; LONGEST_FAST_TEXT];
                copy[..text.len()].copy_from_slice(text);
                Self::Text(copy, text.len())
            }
            _ => return None,
        })
    }

    unsafe fn push(self, state: *mut ffi::lua_State) {
        unsafe {
            match self {
                Self::Nil => ffi::lua_pushnil(state),
                Self::Boolean(value) => ffi::lua_pushboolean(state, value.into()),
                Self::Integer(value) => ffi::lua_pushinteger(state, value),
                Self::Number(value) => ffi::lua_pushnumber(state, value),
                Self::Text(text, size) => {
                    ffi::lua_pushlstring(state, text.as_ptr().cast(), size);
                }
            }
        }
    }
}

pub(super) fn reader(
    lua: &Lua,
    bags: &Rc<StateBags>,
    fast: ffi::lua_CFunction,
    general: impl Fn(&Lua, &[u8], &[u8]) -> Result<Value> + 'static,
    hash: u32,
) -> Result<Function> {
    let convert = string_argument(lua)?;
    let general = lua.create_function(move |lua, (name, key): (Value, Value)| {
        let name = convert_string(&convert, name, hash, 0)?;
        let key = convert_string(&convert, key, hash, 1)?;
        general(lua, c_string(&name.as_bytes()), c_string(&key.as_bytes()))
    })?;
    with_fast_path(lua, &general, bags, fast)
}

unsafe fn stored(state: *mut ffi::lua_State) -> Option<Option<Vec<u8>>> {
    unsafe {
        let bags = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(2)).cast::<StateBags>();
        let (name, key) = (plain_text(state, 1)?, plain_text(state, 2)?);
        Some(bags.world.state_bag_value(c_string(name), c_string(key)))
    }
}

pub(super) unsafe extern "C-unwind" fn read_value(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let Some(data) = stored(state) else {
            return general(state);
        };
        let scalar = data.as_deref().map_or(Some(Scalar::Nil), Scalar::read);
        if let Some(scalar) = scalar {
            drop(data);
            scalar.push(state);
            return 1;
        }
        if data.is_some_and(|data| push_table(state, data)) {
            return 1;
        }
        general(state)
    }
}

pub(super) unsafe extern "C-unwind" fn has_key(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let Some(data) = stored(state) else {
            return general(state);
        };
        if data.is_some_and(|data| data != [0xc0]) {
            ffi::lua_pushinteger(state, 1);
        } else {
            ffi::lua_pushboolean(state, 0);
        }
        1
    }
}
