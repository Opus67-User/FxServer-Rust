use std::{ffi::c_int, fmt::Formatter};

use mlua::ffi;
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};

use super::MAX_DEPTH;

const NULL: c_int = 0;
const OBJECT_META: c_int = 1;
const ARRAY_META: c_int = 2;

unsafe extern "C-unwind" {
    fn fxserver_json_array(state: *mut ffi::lua_State, first: c_int, meta: c_int);
    fn fxserver_json_object(state: *mut ffi::lua_State, first: c_int, meta: c_int);
}

#[derive(Clone, Copy)]
struct Push {
    state: *mut ffi::lua_State,
    constants: c_int,
    depth: usize,
}

struct PushKey {
    state: *mut ffi::lua_State,
    first: bool,
}

pub(super) unsafe fn push_document(
    state: *mut ffi::lua_State,
    input: &[u8],
    constants: c_int,
) -> bool {
    let top = unsafe { ffi::lua_gettop(state) };
    let mut document = serde_json::Deserializer::from_slice(input);
    let push = Push {
        state,
        constants,
        depth: 0,
    };
    let complete = push.deserialize(&mut document).is_ok() && document.end().is_ok();
    if !complete {
        unsafe { ffi::lua_settop(state, top) };
    }
    complete
}

unsafe fn push_text(state: *mut ffi::lua_State, text: &str) {
    unsafe {
        ffi::lua_pushlstring(state, text.as_ptr().cast(), text.len());
    }
}

impl Push {
    fn start_table(self) -> (Self, c_int) {
        unsafe { ffi::lua_pushnil(self.state) };
        let inner = Self {
            depth: self.depth + 1,
            ..self
        };
        (inner, unsafe { ffi::lua_gettop(self.state) })
    }
}

impl<'de> DeserializeSeed<'de> for Push {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        if self.depth >= MAX_DEPTH || unsafe { ffi::lua_checkstack(self.state, 8) } == 0 {
            return Err(Error::custom("too deep or too large"));
        }
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Push {
    type Value = ();

    fn expecting(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        unsafe { ffi::lua_pushvalue(self.state, self.constants + NULL) };
        Ok(())
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        unsafe { ffi::lua_pushboolean(self.state, c_int::from(value)) };
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        unsafe { ffi::lua_pushinteger(self.state, value) };
        Ok(())
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<(), E> {
        match i64::try_from(value) {
            Ok(value) => self.visit_i64(value),
            Err(_) => self.visit_f64(value as f64),
        }
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        unsafe { ffi::lua_pushnumber(self.state, value) };
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        unsafe { push_text(self.state, value) };
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<(), A::Error> {
        let (inner, first) = self.start_table();
        while values.next_element_seed(inner)?.is_some() {}
        unsafe { fxserver_json_array(self.state, first, self.constants + ARRAY_META) };
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> Result<(), A::Error> {
        let (inner, first) = self.start_table();
        let mut key = PushKey {
            state: self.state,
            first: true,
        };
        while values.next_key_seed(&mut key)?.is_some() {
            key.first = false;
            values.next_value_seed(inner)?;
        }
        unsafe { fxserver_json_object(self.state, first, self.constants + OBJECT_META) };
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for &mut PushKey {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        input.deserialize_str(self)
    }
}

impl Visitor<'_> for &mut PushKey {
    type Value = ();

    fn expecting(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.write_str("a JSON object key")
    }

    fn visit_str<E: Error>(self, key: &str) -> Result<(), E> {
        if self.first && key.starts_with("$serde_json::") {
            return Err(Error::custom("reserved JSON key"));
        }
        unsafe { push_text(self.state, key) };
        Ok(())
    }
}

#[test]
fn documents_preserve_types_duplicate_keys_and_fallbacks() -> mlua::Result<()> {
    let lua = mlua::Lua::new();
    super::super::register(&lua)?;
    lua.load(r#"
        for _, padding in ipairs({'', string.rep(' ', 65536)}) do
        local input = padding .. [[{"a":1,"\u0061":2,"a":3,"x":[false,null,"a\nb",1,1.0,18446744073709551615]}]]
        local data, pos = json.decode(input, 1, "null")
        assert(pos == #input + 1 and data.a == 3)
        assert(data.x[1] == false and data.x[2] == "null" and data.x[3] == "a\nb")
        assert(math.type(data.x[4]) == "integer" and math.type(data.x[5]) == "float")
        assert(math.type(data.x[6]) == "float")
        assert(getmetatable(data).__jsontype == "object" and getmetatable(data.x).__jsontype == "array")
        assert(json.decode(padding .. '[1,]')[1] == 1)
        assert(json.decode(padding .. '{"x":') == nil)
        assert(json.decode(padding .. '[null,2]')[2] == 2 and #(json.decode(padding .. '[1,null]')) == 1)
        assert(next((json.decode(padding .. '{"a":null}'))) == nil)
        local own = {}
        assert(getmetatable(json.decode(padding .. '{"a":[]}', 1, nil, own, nil)) == own)
        assert(json.decode(padding .. ('['):rep(63) .. '1' .. (']'):rep(63)))
        local ok, message = pcall(json.decode, padding .. ('['):rep(64) .. '1' .. (']'):rep(64))
        assert(not ok and tostring(message):find('maximum table nesting depth exceeded', 1, true))
        end
        assert(setmetatable({}, json.decode('{"__index":{"found":5}}')).found == 5)
        local long = json.decode('[' .. ('7,'):rep(1200000) .. '{"last":true}]')
        assert(#long == 1200001 and long[1] == 7 and long[1200001].last)
        local wide = {}
        for i = 1, 3000 do wide[i] = ('"k%d":[%d,"v%d"]'):format(i, i, i) end
        wide = json.decode('{' .. table.concat(wide, ',') .. '}')
        for i = 1, 3000 do assert(wide['k' .. i][1] == i and wide['k' .. i][2] == 'v' .. i) end
    "#).exec()
}
