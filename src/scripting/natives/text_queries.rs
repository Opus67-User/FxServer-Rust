use std::{ffi::c_int, rc::Rc, sync::Arc};

use mlua::{Function, Lua, Result, Value, ffi};

use super::arguments::{
    ScalarArgument, convert_string, null_argument_message, plain_text, plain_word, string_argument,
};
use crate::scripting::native_functions::{general, with_fast_path};

const LONGEST_FAST_TEXT: usize = 256;

pub(super) enum Answer {
    Nothing,
    Integer(i32),
    Flag(bool),
    Text(String),
    Listed(Arc<[String]>, i32),
}

impl Answer {
    pub(super) fn text(text: Option<String>) -> Self {
        text.map_or(Self::Nothing, Self::Text)
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Listed(texts, index) => texts.get(*index as usize).map(String::as_str),
            _ => None,
        }
    }

    fn into_value(self, lua: &Lua) -> Result<Value> {
        Ok(match self {
            Self::Integer(value) => Value::Integer(value.into()),
            Self::Flag(true) => Value::Integer(1),
            Self::Flag(false) => Value::Boolean(false),
            answer => match answer.as_text() {
                Some(text) => Value::String(lua.create_string(text)?),
                None => Value::Nil,
            },
        })
    }
}

type Read = dyn Fn(&[u8], i32) -> Answer;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum NullError {
    LuaText,
    RustError,
}

struct TextQuery {
    null_message: Option<String>,
    index: Option<ScalarArgument>,
    read: Box<Read>,
}

pub(super) fn text_query(
    lua: &Lua,
    hash: u32,
    null_error: NullError,
    read: impl Fn(&[u8]) -> Answer + 'static,
) -> Result<Function> {
    let read = Box::new(move |text: &[u8], _| read(text));
    function(lua, hash, null_error, None, read)
}

pub(super) fn indexed_text_query(
    lua: &Lua,
    hash: u32,
    read: impl Fn(&[u8], i32) -> Answer + 'static,
) -> Result<Function> {
    let index = ScalarArgument::new(lua, hash)?;
    function(lua, hash, NullError::LuaText, Some(index), Box::new(read))
}

fn function(
    lua: &Lua,
    hash: u32,
    null_error: NullError,
    index: Option<ScalarArgument>,
    read: Box<Read>,
) -> Result<Function> {
    let query = Rc::new(TextQuery {
        null_message: (null_error == NullError::LuaText)
            .then(|| null_argument_message(hash.into(), 0)),
        index,
        read,
    });
    let asked = Rc::clone(&query);
    let stringify = string_argument(lua)?;
    let general = lua.create_function(move |lua, (text, index): (Value, Value)| {
        let text = convert_string(&stringify, text, hash, 0)?;
        let index = match &asked.index {
            Some(slot) => slot.word(index)?,
            None => 0,
        };
        (asked.read)(&text.as_bytes(), index).into_value(lua)
    })?;
    with_fast_path(lua, &general, &query, answer_text)
}

unsafe fn is_null(state: *mut ffi::lua_State) -> bool {
    unsafe {
        match ffi::lua_type(state, 1) {
            ffi::LUA_TNUMBER => ffi::lua_tonumber(state, 1) == 0.0,
            ffi::LUA_TNONE | ffi::LUA_TNIL | ffi::LUA_TBOOLEAN => ffi::lua_toboolean(state, 1) == 0,
            _ => false,
        }
    }
}

unsafe extern "C-unwind" fn answer_text(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let query = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(2)).cast::<TextQuery>();
        if let Some(message) = &query.null_message
            && is_null(state)
        {
            ffi::lua_pushlstring(state, message.as_ptr().cast(), message.len());
            ffi::lua_error(state);
        }
        let index = match query.index {
            Some(_) => plain_word(state, 2),
            None => Some(0),
        };
        let (Some(text), Some(index)) = (plain_text(state, 1), index) else {
            return general(state);
        };
        let answer = (query.read)(text, index);
        match &answer {
            Answer::Integer(value) => ffi::lua_pushinteger(state, (*value).into()),
            Answer::Flag(true) => ffi::lua_pushinteger(state, 1),
            Answer::Flag(false) => ffi::lua_pushboolean(state, 0),
            _ => {
                let Some(text) = answer.as_text() else {
                    ffi::lua_pushnil(state);
                    return 1;
                };
                let size = text.len();
                if size > LONGEST_FAST_TEXT {
                    drop(answer);
                    return general(state);
                }
                let mut copy = [0; LONGEST_FAST_TEXT];
                copy[..size].copy_from_slice(text.as_bytes());
                drop(answer);
                ffi::lua_pushlstring(state, copy.as_ptr().cast(), size);
            }
        }
        1
    }
}
