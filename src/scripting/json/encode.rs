use std::{borrow::Cow, collections::HashSet, rc::Rc};

use mlua::{Error, Function, Lua, Result, Table, Value};

use super::{MAX_BYTES, MAX_DEPTH, has_type};
use crate::scripting::natives::vectors::{Vector, type_name};

const SPARSE_ARRAY_INDEX_CUTOFF: i64 = 11;

pub(super) fn register(
    lua: &Lua,
    json: &Table,
    settings: Table,
    return_null: Function,
) -> Result<()> {
    json.raw_set(
        "encode",
        lua.create_function(move |lua, (value, options): (Value, Option<Table>)| {
            let option = |name| -> Result<Option<bool>> {
                match &options {
                    Some(table) => table.raw_get(name),
                    None => Ok(None),
                }
            };
            let pretty = match option("pretty")? {
                Some(value) => value,
                None => option("indent")?.unwrap_or(settings.raw_get("pretty")?),
            };
            let mut encoder = Encoder {
                lua,
                output: Vec::new(),
                object_budget: MAX_BYTES,
                null: &return_null,
                sort_keys: option("sort_keys")?.unwrap_or(settings.raw_get("sort_keys")?),
                key_order: match &options {
                    Some(options) => KeyOrder::read(lua, options.raw_get("keyorder")?)?,
                    None => Rc::default(),
                },
                pretty,
                single_line_arrays: option("single_line")?
                    .unwrap_or(settings.raw_get("single_line")?),
                vector_arrays: option("vectorarray")?.unwrap_or(settings.raw_get("vectorarray")?),
                empty_table_as_array: option("empty_table_as_array")?
                    .unwrap_or(settings.raw_get("empty_table_as_array")?),
                with_hole: option("with_hole")?.unwrap_or(settings.raw_get("with_hole")?),
            };
            encoder.encode(value, 0)?;
            lua.create_string(encoder.output)
        })?,
    )
}

#[derive(Default)]
struct KeyOrder {
    keys: Vec<(Value, mlua::LuaString)>,
    strings: HashSet<mlua::LuaString>,
}

impl KeyOrder {
    fn read(lua: &Lua, value: Value) -> Result<Rc<Self>> {
        let mut order = Self::default();
        if let Value::Table(keys) = value {
            for index in 1.. {
                let key = keys.raw_get::<Value>(index)?;
                match &key {
                    Value::Nil => break,
                    Value::String(key) => {
                        order.strings.insert(key.clone());
                    }
                    Value::Integer(_) | Value::Number(_) => {}
                    _ => return Err(key_order_error(&key)),
                }
                if order.keys.len() >= MAX_BYTES / 32 {
                    return Err(Error::runtime("JSON object exceeds the byte limit"));
                }
                let name = lua
                    .coerce_string(key.clone())?
                    .ok_or_else(|| key_order_error(&key))?;
                order.keys.push((key, name));
            }
        }
        Ok(Rc::new(order))
    }
}

fn key_order_error(key: &Value) -> Error {
    Error::runtime(format!(
        "type '{}' is not supported as a keyorder by JSON",
        key.type_name()
    ))
}

struct Encoder<'a> {
    lua: &'a Lua,
    output: Vec<u8>,
    null: &'a Function,
    sort_keys: bool,
    key_order: Rc<KeyOrder>,
    pretty: bool,
    single_line_arrays: bool,
    vector_arrays: bool,
    empty_table_as_array: bool,
    with_hole: bool,
    object_budget: usize,
}

impl Encoder<'_> {
    fn push(&mut self, text: &str) -> Result<()> {
        self.push_bytes(text.as_bytes())
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.output.len() + bytes.len() > MAX_BYTES {
            return Err(Error::runtime("JSON output exceeds the byte limit"));
        }
        self.output.extend_from_slice(bytes);
        Ok(())
    }

    fn string(&mut self, value: &[u8]) -> Result<()> {
        if value.len() > MAX_BYTES {
            return Err(Error::runtime("JSON string exceeds the byte limit"));
        }

        self.push("\"")?;
        let mut start = 0;
        for (index, &byte) in value.iter().enumerate() {
            let buffer;
            let escape: &[u8] = match byte {
                b'"' => b"\\\"",
                b'\\' => b"\\\\",
                8 => b"\\b",
                12 => b"\\f",
                b'\n' => b"\\n",
                b'\r' => b"\\r",
                b'\t' => b"\\t",
                0..=31 => {
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    buffer = [
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        b'0' + (byte >> 4),
                        HEX[(byte & 15) as usize],
                    ];
                    &buffer
                }
                _ => continue,
            };
            if start < index {
                self.push_bytes(&value[start..index])?;
            }
            self.push_bytes(escape)?;
            start = index + 1;
        }
        self.push_bytes(&value[start..])?;
        self.push("\"")
    }

    fn encode(&mut self, value: Value, depth: usize) -> Result<()> {
        match value {
            Value::Nil => self.push("null"),
            Value::Boolean(value) => self.push(if value { "true" } else { "false" }),
            Value::Integer(value) => self.push(&value.to_string()),
            Value::Number(value) if value.is_nan() => self.push("NaN"),
            Value::Number(f64::INFINITY) => self.push("Infinity"),
            Value::Number(f64::NEG_INFINITY) => self.push("-Infinity"),
            Value::Number(value) => {
                self.push(&serde_json::to_string(&value).map_err(Error::external)?)
            }
            Value::String(value) => self.string(&value.as_bytes()),
            Value::Function(value) if &value == self.null => self.push("null"),
            Value::Table(table) => self.table(table, depth),
            Value::UserData(data) if data.is::<Vector>() => {
                let vector = *data.borrow::<Vector>()?;
                self.check_depth(depth)?;
                let components = vector
                    .components()
                    .map(|component| Value::Number(f64::from(component)));
                if self.vector_arrays {
                    return self.array(components.map(Ok), depth);
                }
                self.push("{")?;
                for (index, (key, component)) in
                    ["x", "y", "z", "w"].into_iter().zip(components).enumerate()
                {
                    self.member(index, key.as_bytes(), component, depth)?;
                }
                self.end_object(depth, true)
            }
            value => Err(Error::runtime(format!(
                "type '{}' is not supported by JSON",
                type_name(&value)
            ))),
        }
    }

    fn newline(&mut self, depth: usize) -> Result<()> {
        self.push("\n")?;
        for _ in 0..depth {
            self.push("    ")?;
        }
        Ok(())
    }

    fn check_depth(&self, depth: usize) -> Result<()> {
        if depth >= MAX_DEPTH {
            return Err(Error::runtime("maximum table nesting depth exceeded"));
        }
        Ok(())
    }

    fn array(&mut self, values: impl Iterator<Item = Result<Value>>, depth: usize) -> Result<()> {
        let mut has_values = false;
        self.push("[")?;
        for (index, value) in values.enumerate() {
            has_values = true;
            if index > 0 {
                self.push(",")?;
            }
            if self.pretty {
                if !self.single_line_arrays {
                    self.newline(depth + 1)?;
                } else if index > 0 {
                    self.push(" ")?;
                }
            }
            self.encode(value?, depth + 1)?;
        }
        if has_values && self.pretty && !self.single_line_arrays {
            self.newline(depth)?;
        }
        self.push("]")
    }

    fn table(&mut self, table: Table, depth: usize) -> Result<()> {
        self.check_depth(depth)?;
        let mut last = 0;
        let mut present = 0;
        let mut array = true;
        table.for_each::<Value, Value>(|key, _| {
            if let Value::Integer(index @ 1..) = key {
                last = last.max(index);
                present += 1;
            } else {
                array = false;
            }
            Ok(())
        })?;
        let encode_as_array = array
            && if last == 0 {
                self.empty_table_as_array && !has_type(&table, "object")?
            } else {
                last == present
                    || (self.with_hole && (last < SPARSE_ARRAY_INDEX_CUTOFF || present >= last / 2))
            };
        if encode_as_array {
            return self.array((1..=last).map(|index| table.raw_get(index)), depth);
        }

        self.push("{")?;
        let order = match table.metatable() {
            Some(meta) => match meta.raw_get::<Value>("__jsonorder")? {
                Value::Nil => self.key_order.clone(),
                value => {
                    let value = match value {
                        Value::Function(callback) => callback.call::<Value>(table.clone())?,
                        value => value,
                    };
                    if !matches!(value, Value::Table(_)) {
                        return Err(Error::runtime("Invalid __jsonorder result"));
                    }
                    KeyOrder::read(self.lua, value)?
                }
            },
            None => self.key_order.clone(),
        };
        let mut written = 0;
        for (key, name) in &order.keys {
            self.object_budget = self
                .object_budget
                .checked_sub(32)
                .ok_or_else(|| Error::runtime("JSON object exceeds the byte limit"))?;
            let value = table.get::<Value>(key.clone())?;
            if !matches!(value, Value::Nil) {
                self.member(written, &name.as_bytes(), value, depth)?;
                written += 1;
            }
        }
        let mut entries = Vec::new();
        table.for_each::<Value, Value>(|key, value| {
            let bytes;
            let key = match &key {
                Value::String(key) if order.strings.contains(key) => return Ok(()),
                Value::String(key) => {
                    bytes = key.as_bytes();
                    Cow::Borrowed(bytes.as_ref())
                }
                Value::Integer(_) | Value::Number(_)
                    if self.sort_keys || !order.keys.is_empty() =>
                {
                    return Ok(());
                }
                Value::Integer(key) => Cow::Owned(key.to_string().into_bytes()),
                Value::Number(key) => Cow::Owned(key.to_string().into_bytes()),
                key => return Err(key_order_error(key)),
            };
            self.object_budget = self
                .object_budget
                .checked_sub(key.len() + 32)
                .ok_or_else(|| Error::runtime("JSON object exceeds the byte limit"))?;
            entries.push((key.into_owned(), value));
            Ok(())
        })?;
        if self.sort_keys {
            entries.sort_by(|(left, _), (right, _)| left.cmp(right));
        }
        let nonempty = written != 0 || !entries.is_empty();
        for (index, (key, value)) in entries.into_iter().enumerate() {
            self.member(written + index, &key, value, depth)?;
        }
        self.end_object(depth, nonempty)
    }

    fn member(&mut self, index: usize, key: &[u8], value: Value, depth: usize) -> Result<()> {
        if index != 0 {
            self.push(",")?;
        }
        if self.pretty {
            self.newline(depth + 1)?;
        }
        self.string(key)?;
        self.push(if self.pretty { ": " } else { ":" })?;
        self.encode(value, depth + 1)
    }

    fn end_object(&mut self, depth: usize, nonempty: bool) -> Result<()> {
        if nonempty && self.pretty {
            self.newline(depth)?;
        }
        self.push("}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_exact_bytes() -> Result<()> {
        let lua = Lua::new();
        super::super::register(&lua)?;
        lua.globals().set("limit", MAX_BYTES)?;
        lua.load(
            r#"
            local span = string.rep("a", 65536)
            local controls = {}
            for i = 0, 31 do controls[i + 1] = string.char(i) end
            local raw = table.concat(controls) .. '"\\' .. string.char(128, 255)
            local escaped = [[\u0000\u0001\u0002\u0003\u0004\u0005\u0006\u0007\b\t\n\u000B\f\r\u000E\u000F\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017\u0018\u0019\u001A\u001B\u001C\u001D\u001E\u001F\"\\]] .. string.char(128, 255)
            assert(json.encode(span .. raw .. span) == '"' .. span .. escaped .. span .. '"')
            local fits = string.rep("x", limit - 8)
            assert(json.encode(fits .. "\0") == '"' .. fits .. [[\u0000"]])
            local ok, err = pcall(json.encode, fits .. "x\0")
            assert(not ok and tostring(err):find("JSON output exceeds the byte limit", 1, true))
            "#,
        )
        .exec()
    }

    #[test]
    fn json_object_key_byte_limits() -> Result<()> {
        let lua = Lua::new();
        super::super::register(&lua)?;
        lua.globals().set("limit", MAX_BYTES)?;
        lua.load(
            r#"
            local function rejected(key, options, expected)
                local ok, err = pcall(json.encode, {[key] = 1}, options)
                assert(not ok and tostring(err):find(expected, 1, true), tostring(err))
            end
            local large = string.rep("x", limit + 1)
            rejected(large, nil, "JSON object exceeds the byte limit")
            rejected(large, {sort_keys = true}, "JSON object exceeds the byte limit")
            rejected(large, {keyorder = {large}}, "JSON string exceeds the byte limit")
            local fits = string.rep("x", limit - 32)
            rejected(fits .. "x", nil, "JSON object exceeds the byte limit")
            assert(json.encode({[fits] = 1}) == '{"' .. fits .. '":1}')
            "#,
        )
        .exec()
    }
}
