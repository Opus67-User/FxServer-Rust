use std::borrow::Cow;

use mlua::{Error, Lua, Table, Value};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

use super::{MAX_DEPTH, set_metatable};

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
        Ok(i64::try_from(value).map_or_else(|_| Document::Number(value as f64), Document::Integer))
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
        depth: usize,
    ) -> mlua::Result<Value> {
        if depth >= MAX_DEPTH {
            return Err(Error::runtime("maximum table nesting depth exceeded"));
        }
        Ok(match self {
            Self::Null => null.clone(),
            Self::Boolean(value) => Value::Boolean(value),
            Self::Integer(value) => Value::Integer(value),
            Self::Number(value) => Value::Number(value),
            Self::Text(value) => Value::String(lua.create_string(value.as_bytes())?),
            Self::Array(values) => {
                let table = lua.create_table_with_capacity(values.len(), 0)?;
                for (index, value) in values.into_iter().enumerate() {
                    table.raw_set(index + 1, value.into_lua(lua, null, metas, depth + 1)?)?;
                }
                set_metatable(&table, Some(metas.1))?;
                Value::Table(table)
            }
            Self::Object(fields) => {
                let table = lua.create_table_with_capacity(0, fields.len())?;
                for (key, value) in fields {
                    table.raw_set(key.as_ref(), value.into_lua(lua, null, metas, depth + 1)?)?;
                }
                set_metatable(&table, Some(metas.0))?;
                Value::Table(table)
            }
        })
    }
}

#[test]
fn large_documents_preserve_types_duplicate_keys_and_fallbacks() -> mlua::Result<()> {
    let lua = Lua::new();
    super::super::register(&lua)?;
    lua.load(r#"
        local padding = string.rep(' ', 65536)
        local input = padding .. [[{"a":1,"\u0061":2,"a":3,"x":[false,null,"a\nb",1,1.0,18446744073709551615]}]]
        local data, pos = json.decode(input, 1, "null")
        assert(pos == #input + 1 and data.a == 3)
        assert(data.x[1] == false and data.x[2] == "null" and data.x[3] == "a\nb")
        assert(math.type(data.x[4]) == "integer" and math.type(data.x[5]) == "float")
        assert(math.type(data.x[6]) == "float")
        assert(getmetatable(data).__jsontype == "object" and getmetatable(data.x).__jsontype == "array")
        assert(json.decode(padding .. '[1,]')[1] == 1)
        assert(json.decode(padding .. '{"x":') == nil)
    "#).exec()
}
