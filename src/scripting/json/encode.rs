use std::{
    borrow::Cow,
    collections::HashSet,
    ffi::{c_int, c_void},
    rc::Rc,
};

use mlua::{AnyUserData, Error, Function, Lua, Result, Table, Value, ffi};

use super::{MAX_BYTES, MAX_DEPTH, has_type};
use crate::scripting::natives::vectors::{Vector, type_name};

const SPARSE_ARRAY_INDEX_CUTOFF: i64 = 11;
const MAX_PLAIN_DEPTH: usize = 32;
const OUTPUT_BYTES: usize = 1024;

pub(super) fn register(
    lua: &Lua,
    json: &Table,
    settings: Table,
    return_null: Function,
) -> Result<()> {
    let describe_vector = lua.create_function(|lua, data: AnyUserData| {
        let vector = *data.borrow::<Vector>()?;
        let mut description = vector.bytes();
        description.push(vector.tag() as u8);
        lua.create_string(description)
    })?;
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
                output: Vec::with_capacity(OUTPUT_BYTES),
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
            if !encoder.plain(&value, &describe_vector)? {
                encoder.encode(value, 0)?;
            }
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
    fn plain(&mut self, value: &Value, describe_vector: &Function) -> Result<bool> {
        if self.pretty || self.sort_keys || !self.key_order.keys.is_empty() || !value.is_table() {
            return Ok(false);
        }
        let null = self.null.to_pointer();
        let mut complete = false;
        let lua = self.lua;
        unsafe {
            lua.exec_raw::<()>((value, describe_vector), |state| {
                complete = self.raw_table(state, 1, 0, null);
                ffi::lua_settop(state, 0);
            })?;
        }
        if !complete {
            self.output.clear();
            self.object_budget = MAX_BYTES;
        }
        Ok(complete)
    }

    unsafe fn raw_value(
        &mut self,
        state: *mut ffi::lua_State,
        depth: usize,
        null: *const c_void,
    ) -> bool {
        unsafe {
            let index = ffi::lua_gettop(state);
            let written = match ffi::lua_type(state, index) {
                ffi::LUA_TNIL => self.push("null"),
                ffi::LUA_TBOOLEAN => {
                    self.encode(Value::Boolean(ffi::lua_toboolean(state, index) != 0), depth)
                }
                ffi::LUA_TNUMBER if ffi::lua_isinteger(state, index) != 0 => {
                    self.encode(Value::Integer(ffi::lua_tointeger(state, index)), depth)
                }
                ffi::LUA_TNUMBER => {
                    self.encode(Value::Number(ffi::lua_tonumber(state, index)), depth)
                }
                ffi::LUA_TSTRING => self.string(raw_string(state, index)),
                ffi::LUA_TFUNCTION if ffi::lua_topointer(state, index) == null => self.push("null"),
                ffi::LUA_TTABLE => return self.raw_table(state, index, depth, null),
                ffi::LUA_TUSERDATA => {
                    ffi::lua_pushvalue(state, 2);
                    ffi::lua_pushvalue(state, index);
                    if ffi::lua_pcall(state, 1, 1, 0) != ffi::LUA_OK {
                        return false;
                    }
                    let Some(vector) = raw_string(state, -1)
                        .split_last()
                        .and_then(|(&tag, bytes)| Vector::from_bytes(tag as i8, bytes))
                    else {
                        return false;
                    };
                    self.vector(vector, depth)
                }
                _ => return false,
            };
            written.is_ok()
        }
    }

    unsafe fn raw_table(
        &mut self,
        state: *mut ffi::lua_State,
        index: c_int,
        depth: usize,
        null: *const c_void,
    ) -> bool {
        unsafe {
            if depth >= MAX_PLAIN_DEPTH || ffi::lua_checkstack(state, 6) == 0 {
                return false;
            }
            let mut object = false;
            if ffi::lua_getmetatable(state, index) != 0 {
                ffi::lua_pushstring(state, c"__jsonorder".as_ptr());
                if ffi::lua_rawget(state, -2) != ffi::LUA_TNIL {
                    return false;
                }
                ffi::lua_pushstring(state, c"__jsontype".as_ptr());
                object = ffi::lua_rawget(state, -3) == ffi::LUA_TSTRING
                    && raw_string(state, -1) == b"object";
                ffi::lua_pop(state, 3);
            }
            let mut last = 0;
            let mut present = 0;
            let mut array = true;
            ffi::lua_pushnil(state);
            while ffi::lua_next(state, index) != 0 {
                if ffi::lua_isinteger(state, -2) == 0 || ffi::lua_tointeger(state, -2) <= 0 {
                    array = false;
                    ffi::lua_pop(state, 2);
                    break;
                }
                last = last.max(ffi::lua_tointeger(state, -2));
                present += 1;
                ffi::lua_pop(state, 1);
            }
            if array && self.is_array(last, present, object) {
                let top = ffi::lua_gettop(state);
                let mut separator = "[";
                for position in 1..=last {
                    ffi::lua_rawgeti(state, index, position);
                    if self.push(separator).is_err() || !self.raw_value(state, depth + 1, null) {
                        return false;
                    }
                    separator = ",";
                    ffi::lua_settop(state, top);
                }
                return (last > 0 || self.push(separator).is_ok()) && self.push("]").is_ok();
            }
            let mut separator = "{";
            ffi::lua_pushnil(state);
            while ffi::lua_next(state, index) != 0 {
                let value = ffi::lua_gettop(state);
                if self.push(separator).is_err()
                    || !self.raw_key(state, value - 1)
                    || self.push(":").is_err()
                    || !self.raw_value(state, depth + 1, null)
                {
                    return false;
                }
                separator = ",";
                ffi::lua_settop(state, value - 1);
            }
            (separator == "," || self.push(separator).is_ok()) && self.push("}").is_ok()
        }
    }

    unsafe fn raw_key(&mut self, state: *mut ffi::lua_State, index: c_int) -> bool {
        unsafe {
            let key = match ffi::lua_type(state, index) {
                ffi::LUA_TSTRING => Cow::Borrowed(raw_string(state, index)),
                ffi::LUA_TNUMBER if ffi::lua_isinteger(state, index) != 0 => {
                    Cow::Owned(ffi::lua_tointeger(state, index).to_string().into_bytes())
                }
                ffi::LUA_TNUMBER => {
                    Cow::Owned(ffi::lua_tonumber(state, index).to_string().into_bytes())
                }
                _ => return false,
            };
            let Some(budget) = self.object_budget.checked_sub(key.len() + 32) else {
                return false;
            };
            self.object_budget = budget;
            self.string(&key).is_ok()
        }
    }

    fn is_array(&self, last: i64, present: i64, object: bool) -> bool {
        if last == 0 {
            return self.empty_table_as_array && !object;
        }
        last == present
            || (self.with_hole && (last < SPARSE_ARRAY_INDEX_CUTOFF || present >= last / 2))
    }

    fn vector(&mut self, vector: Vector, depth: usize) -> Result<()> {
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

    fn push(&mut self, text: &str) -> Result<()> {
        self.push_bytes(text.as_bytes())
    }

    fn number(&mut self, value: impl serde::Serialize) -> Result<()> {
        let start = self.output.len();
        serde_json::to_writer(&mut self.output, &value).map_err(Error::external)?;
        if self.output.len() > MAX_BYTES {
            self.output.truncate(start);
            return Err(Error::runtime("JSON output exceeds the byte limit"));
        }
        Ok(())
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

        let is_clean = !value.iter().fold(false, |escaped, &byte| {
            escaped | (byte < b' ') | (byte == b'"') | (byte == b'\\')
        });
        if is_clean && self.output.len() + value.len() + 2 <= MAX_BYTES {
            self.output.reserve(value.len() + 2);
            self.output.push(b'"');
            self.output.extend_from_slice(value);
            self.output.push(b'"');
            return Ok(());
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
            Value::Integer(value) => self.number(value),
            Value::Number(value) if value.is_nan() => self.push("NaN"),
            Value::Number(f64::INFINITY) => self.push("Infinity"),
            Value::Number(f64::NEG_INFINITY) => self.push("-Infinity"),
            Value::Number(value) => self.number(value),
            Value::String(value) => self.string(&value.as_bytes()),
            Value::Function(value) if &value == self.null => self.push("null"),
            Value::Table(table) => self.table(table, depth),
            Value::UserData(data) if data.is::<Vector>() => {
                let vector = *data.borrow::<Vector>()?;
                self.vector(vector, depth)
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
        if array && self.is_array(last, present, has_type(&table, "object")?) {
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

unsafe fn raw_string<'a>(state: *mut ffi::lua_State, index: c_int) -> &'a [u8] {
    unsafe {
        let mut length = 0;
        let text = ffi::lua_tolstring(state, index, &mut length);
        std::slice::from_raw_parts(text.cast(), length)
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
    fn plain_and_general_paths_write_the_same_json() -> Result<()> {
        let lua = Lua::new();
        super::super::register(&lua)?;
        crate::scripting::natives::vectors::register(&lua)?;
        lua.load(
            r#"
            local wraps = 33
            local function general(value)
                for _ = 1, wraps do value = {value} end
                local text = json.encode(value)
                return text:sub(wraps + 1, -wraps - 1)
            end
            local seed = 11
            local function random(n) seed = (seed * 1103515245 + 12345) % 2147483648 return seed % n end
            local leaves = {0, -7, math.maxinteger, 1.0, 0.1, -0.0, 1e300, 0/0, 1/0, -1/0, true, false, '',
                'text', 'a"\\\n\1\255', json.null, vector2(1, 2.5), vector3(-1, 0, 3), vector4(1, 2, 3, 4),
                quat(1, 2, 3, 4), {}, json.object({}), json.array({}), json.decode('{"b":[1,{"c":null}],"a":{}}')}
            local function value(depth)
                local kind = random(depth > 3 and 3 or 8)
                if kind < 3 then return leaves[random(#leaves) + 1] end
                local t = {}
                for i = 1, random(14) do
                    if kind < 5 then t[i] = value(depth + 1)
                    elseif kind == 5 then t['k' .. random(30)] = value(depth + 1)
                    elseif kind == 6 then t[random(16) + 1] = value(depth + 1)
                    else t[random(2) == 0 and i - 3 or i + 0.5] = value(depth + 1) end
                end
                return t
            end
            for _, empty in ipairs({true, false}) do
                for _, holes in ipairs({true, false}) do
                    json.setoption('empty_table_as_array', empty)
                    json.setoption('with_hole', holes)
                    for round = 1, 300 do
                        local v = {value(0), random(3)}
                        assert(json.encode(v) == general(v), round)
                    end
                end
            end
            json.setoption('vectorarray', true)
            assert(json.encode({vector3(1, 2, 3), {vector2(1, 2), 5}}) == '[[1.0,2.0,3.0],[[1.0,2.0],5]]')
            local ordered = setmetatable({b = 1, a = 2, c = 3}, {__jsonorder = {'c', 'a'}})
            assert(json.encode({ordered}) == '[{"c":3,"a":2,"b":1}]')
            for _, bad in ipairs({print, coroutine.create(print), {[{}] = 1}, {[true] = 1}}) do
                local ok, message = pcall(json.encode, {{bad}})
                local expected, second = pcall(general, {{bad}})
                assert(not ok and not expected)
                assert(tostring(message):match('^[^\n]*') == tostring(second):match('^[^\n]*'), message)
            end
            local cycle = {} cycle[1] = cycle
            assert(not pcall(json.encode, cycle) and json.encode({{1}}) == '[[1]]')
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
