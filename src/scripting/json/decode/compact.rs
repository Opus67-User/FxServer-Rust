use std::{borrow::Cow, ffi::c_int};

use mlua::{Error, Lua, Table, Value, ffi};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

use super::MAX_DEPTH;

pub(super) enum Document<'a> {
    Null,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(Cow<'a, str>),
    Array(Vec<Self>),
    Object(Vec<(Cow<'a, str>, Self)>),
}

struct Reader;

#[derive(serde::Deserialize)]
struct Key<'a>(#[serde(borrow)] Cow<'a, str>);

impl<'de> Deserialize<'de> for Document<'de> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(Reader)
    }
}

impl<'de> Visitor<'de> for Reader {
    type Value = Document<'de>;

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Document::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(Document::Boolean(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
        Ok(Document::Integer(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(i64::try_from(value).map_or(Document::Number(value as f64), Document::Integer))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
        Ok(Document::Number(value))
    }

    fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E> {
        Ok(Document::Text(Cow::Borrowed(value)))
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
        Ok(Document::Text(Cow::Owned(value.to_owned())))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(value) = values.next_element()? {
            items.push(value);
        }
        Ok(Document::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
        let mut fields = Vec::new();
        while let Some(Key(key)) = values.next_key()? {
            if fields.is_empty() && key.starts_with("$serde_json::") {
                return Err(serde::de::Error::custom("reserved JSON key"));
            }
            fields.push((key, values.next_value()?));
        }
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        fields.dedup_by(|later, earlier| {
            if later.0 != earlier.0 {
                return false;
            }
            std::mem::swap(later, earlier);
            true
        });
        Ok(Document::Object(fields))
    }
}

impl Document<'_> {
    pub(super) fn into_lua(
        self,
        lua: &Lua,
        null: &Value,
        metas: (&Table, &Table),
    ) -> mlua::Result<Value> {
        let mut complete = false;
        let value = unsafe {
            lua.exec_raw((null, metas.0, metas.1), |state| {
                complete = self.push(state, 0);
                ffi::lua_replace(state, 1);
                ffi::lua_settop(state, 1);
            })
        }?;
        if !complete {
            return Err(Error::runtime("maximum table nesting depth exceeded"));
        }
        Ok(value)
    }

    unsafe fn push(&self, state: *mut ffi::lua_State, depth: usize) -> bool {
        unsafe {
            if depth >= MAX_DEPTH || ffi::lua_checkstack(state, 4) == 0 {
                ffi::lua_pushnil(state);
                return false;
            }
            match self {
                Self::Null => ffi::lua_pushvalue(state, 1),
                Self::Boolean(value) => ffi::lua_pushboolean(state, c_int::from(*value)),
                Self::Integer(value) => ffi::lua_pushinteger(state, *value),
                Self::Number(value) => ffi::lua_pushnumber(state, *value),
                Self::Text(value) => push_text(state, value),
                Self::Array(values) => {
                    ffi::lua_createtable(state, values.len() as c_int, 0);
                    for (index, value) in values.iter().enumerate() {
                        if !value.push(state, depth + 1) {
                            return false;
                        }
                        ffi::lua_rawseti(state, -2, index as ffi::lua_Integer + 1);
                    }
                    ffi::lua_pushvalue(state, 3);
                    ffi::lua_setmetatable(state, -2);
                }
                Self::Object(fields) => {
                    ffi::lua_createtable(state, 0, fields.len() as c_int);
                    for (key, value) in fields {
                        push_text(state, key);
                        if !value.push(state, depth + 1) {
                            return false;
                        }
                        ffi::lua_rawset(state, -3);
                    }
                    ffi::lua_pushvalue(state, 2);
                    ffi::lua_setmetatable(state, -2);
                }
            }
            true
        }
    }
}

unsafe fn push_text(state: *mut ffi::lua_State, text: &str) {
    unsafe {
        ffi::lua_pushlstring(state, text.as_ptr().cast(), text.len());
    }
}

#[test]
fn documents_preserve_types_duplicate_keys_and_fallbacks() -> mlua::Result<()> {
    let lua = Lua::new();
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
    "#).exec()
}
