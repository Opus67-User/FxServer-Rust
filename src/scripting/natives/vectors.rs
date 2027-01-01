mod arithmetic;
mod constructors;
mod glm;
mod index;
mod math;
mod matrix;

use std::ffi::{c_int, c_void};

use mlua::{AnyUserData, Error, Function, IntoLua, Lua, MetaMethod, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn lua_pushvector(state: *mut ffi::lua_State, components: *const f32, kind: c_int);
    fn lua_setvectormetatable(state: *mut ffi::lua_State, secret: *const u64);
    fn lua_unpackvector(state: *mut ffi::lua_State, index: c_int) -> c_int;
    fn lua_tovector(state: *mut ffi::lua_State, index: c_int, kind: *mut c_int) -> *const f32;
    fn lua_vectoraddress(pointer: *const c_void, kind: *mut c_int) -> *const f32;
}

const METATABLE: &str = "resource.vector_metatable";

#[derive(Clone, Copy, PartialEq)]
pub(in crate::scripting) struct Vector {
    tag: i8,
    components: [f32; 4],
}

impl Vector {
    pub(super) fn xyz([x, y, z]: [f32; 3]) -> Self {
        Self {
            tag: 21,
            components: [x, y, z, 0.0],
        }
    }

    pub(in crate::scripting) fn read(data: &AnyUserData) -> Option<Self> {
        let mut kind = 0;
        unsafe {
            let components = lua_vectoraddress(data.to_pointer(), &mut kind);
            (!components.is_null()).then(|| Self {
                tag: kind as i8,
                components: *components.cast(),
            })
        }
    }

    pub(super) unsafe fn push(self, state: *mut ffi::lua_State) {
        unsafe { lua_pushvector(state, self.components.as_ptr(), self.tag.into()) }
    }

    fn dimensions(self) -> usize {
        match self.tag {
            20 => 2,
            21 => 3,
            _ => 4,
        }
    }

    pub(in crate::scripting) fn components(self) -> impl Iterator<Item = f32> {
        self.components.into_iter().take(self.dimensions())
    }

    pub(in crate::scripting) fn tag(self) -> i8 {
        self.tag
    }

    pub(in crate::scripting) fn bytes(self) -> Vec<u8> {
        self.components[..self.dimensions()]
            .iter()
            .flat_map(|component| component.to_le_bytes())
            .collect()
    }

    pub(in crate::scripting) fn from_bytes(tag: i8, bytes: &[u8]) -> Option<Self> {
        let mut vector = Self {
            tag,
            components: [0.0; 4],
        };
        if bytes.len() != vector.dimensions() * 4 {
            return None;
        }
        for (component, bytes) in vector.components.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *component = f32::from_le_bytes(*bytes);
        }
        Some(vector)
    }
}

pub(in crate::scripting) fn type_name(value: &Value) -> &'static str {
    if vector(value).is_some() {
        "vector"
    } else if matrix::matrix(value).is_some() {
        "matrix"
    } else if matches!(value, Value::Integer(_)) {
        "number"
    } else if matches!(value, Value::LightUserData(_)) {
        "userdata"
    } else {
        value.type_name()
    }
}

fn display(value: f32) -> String {
    if value.is_nan() {
        let text = if value.is_sign_negative() {
            "-nan(ind)"
        } else {
            "nan"
        };
        return text.into();
    }
    format!("{value:.6}")
}

pub(in crate::scripting) fn location(lua: &Lua, level: usize) -> String {
    lua.inspect_stack(level, |frame| {
        Some(format!(
            "{}:{}: ",
            frame.source().short_src?,
            frame.current_line()?
        ))
    })
    .flatten()
    .unwrap_or_default()
}

impl IntoLua for Vector {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        unsafe { lua.exec_raw((), |state| self.push(state)) }
    }
}

fn expect(value: &Value) -> mlua::Result<Vector> {
    vector(value).ok_or_else(|| Error::runtime("vector expected"))
}

fn display_vector(value: Vector) -> String {
    use std::fmt::Write;

    let mut output = String::with_capacity(64);
    let append = |output: &mut String, v: f32| output.push_str(&display(v));
    let quaternion = value.tag == 23;
    let dimensions = if quaternion {
        output.push_str("quat(");
        append(&mut output, value.components[3]);
        output.push_str(", {");
        3
    } else {
        write!(output, "vec{}(", value.dimensions()).unwrap();
        value.dimensions()
    };
    for (index, &component) in value.components[..dimensions].iter().enumerate() {
        if index != 0 {
            output.push_str(", ");
        }
        append(&mut output, component);
    }
    output.push_str(if quaternion { "})" } else { ")" });
    output
}

fn metatable(lua: &Lua) -> mlua::Result<Table> {
    let metatable = lua.create_table()?;
    let set =
        |operation: MetaMethod, function: Function| metatable.raw_set(operation.name(), function);
    metatable.raw_set(MetaMethod::Type.name(), "vector")?;
    arithmetic::register(lua, &metatable)?;
    set(
        MetaMethod::Index,
        lua.create_function(|lua, (value, key): (Value, Value)| expect(&value)?.index(lua, key))?,
    )?;
    set(
        MetaMethod::NewIndex,
        lua.create_function(|_, ()| {
            Err::<(), _>(Error::runtime("attempt to mutate a vector value"))
        })?,
    )?;
    set(MetaMethod::Call, unsafe {
        lua.create_c_function(components)?
    })?;
    set(
        MetaMethod::Eq,
        lua.create_function(|_, (left, right): (Value, Value)| {
            Ok(vector(&left).is_some_and(|left| vector(&right) == Some(left)))
        })?,
    )?;
    set(
        MetaMethod::Unm,
        lua.create_function(|_, value: Value| {
            let mut result = expect(&value)?;
            result.components = result.components.map(|component| -component);
            Ok(result)
        })?,
    )?;
    set(
        MetaMethod::ToString,
        lua.create_function(|_, value: Value| expect(&value).map(display_vector))?,
    )?;
    Ok(metatable)
}

unsafe extern "C-unwind" fn vector_type(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let mut kind = 0;
        if lua_tovector(state, 1, &mut kind).is_null() {
            ffi::lua_settop(state, 1);
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(1));
            ffi::lua_rotate(state, 1, 1);
            ffi::lua_call(state, 1, 1);
        } else {
            let name = match kind {
                20 => c"vector2",
                21 => c"vector3",
                22 => c"vector4",
                _ => c"quat",
            };
            ffi::lua_pushstring(state, name.as_ptr());
        }
        1
    }
}

unsafe extern "C-unwind" fn components(state: *mut ffi::lua_State) -> c_int {
    unsafe { lua_unpackvector(state, 1) }
}

fn vector(value: &Value) -> Option<Vector> {
    if let Value::UserData(data) = value {
        return Vector::read(data);
    }
    None
}

fn metafield(value: &Value, name: &str) -> mlua::Result<Value> {
    match value {
        Value::Table(table) => match table.metatable() {
            Some(mt) => mt.raw_get(name),
            None => Ok(Value::Nil),
        },
        Value::UserData(data) if Vector::read(data).is_none() => data.metatable()?.get(name),
        _ => Ok(Value::Nil),
    }
}

pub(in crate::scripting) fn register(lua: &Lua) -> mlua::Result<()> {
    let metatable = metatable(lua)?;
    lua.set_named_registry_value(METATABLE, &metatable)?;
    let mut secret = [0; 2];
    for word in &mut secret {
        *word = getrandom::u64().map_err(Error::external)?;
    }
    unsafe {
        lua.exec_raw::<()>(metatable, |state| {
            lua_setvectormetatable(state, secret.as_ptr());
        })?;
    }
    math::register(lua)?;
    index::register(lua)?;
    let globals = lua.globals();
    let original_type: Function = globals.raw_get("type")?;
    let general = lua.create_function(move |lua, value: Value| {
        if matrix::matrix(&value).is_some() {
            return lua.create_string("matrix");
        }
        original_type.call(value)
    })?;
    let script_type: Function = unsafe {
        lua.exec_raw(general, |state| {
            ffi::lua_pushcclosure(state, vector_type, 1);
        })?
    };
    globals.raw_set("type", script_type)?;
    constructors::register(lua)?;
    matrix::register(lua)?;
    glm::register(lua)
}

#[cfg(test)]
mod tests {

    #[test]
    fn matches_pinned_cfxlua_vector_probe() {
        let lua = crate::scripting::new_vm().unwrap();
        super::register(&lua).unwrap();
        let checked = lua
            .load(include_str!("vectors/probe.lua"))
            .set_name("Vector probe")
            .eval::<usize>()
            .unwrap();
        assert_eq!(checked, 65);
    }

    #[test]
    fn made_up_coordinates_do_not_share_one_chain() -> mlua::Result<()> {
        let lua = crate::scripting::new_vm().unwrap();
        super::register(&lua)?;
        lua.load_std_libs(mlua::StdLib::OS)?;
        lua.load(
            r#"
            local mask, factor, inverse = 0xffffffff, 0x9E3779B1, 1
            for _ = 1, 5 do inverse = inverse * (2 - factor * inverse) & mask end
            assert(factor * inverse & mask == 1)
            local function step(hash, word)
                hash = (hash ~ word) * factor & mask
                return hash ~ (hash >> 15)
            end
            local function back(hash)
                hash = hash ~ (hash >> 15) ~ (hash >> 30)
                return hash * inverse & mask
            end
            local function float(word) return (string.unpack('<f', string.pack('<I4', word))) end
            local function word(number) return (string.unpack('<I4', string.pack('<f', number))) end
            local target = back(back(0x12345678))
            local colliding, ordinary, count = {}, {}, 40000
            local index = 0
            while #colliding < count do
                index = index + 1
                local before = step(step(21, word(index + 0.5)), word(3.25))
                local last = target ~ before
                if last & 0x7f800000 ~= 0x7f800000 then
                    assert(back(back(step(step(before, last), 0))) == back(back(0x12345678)))
                    colliding[#colliding + 1] = float(last)
                    ordinary[#ordinary + 1] = index + 0.5
                end
            end
            local function build(values, third)
                collectgarbage()
                local start, kept = os.clock(), {}
                for i = 1, count do
                    kept[i] = third and vector3(ordinary[i], 3.25, values[i]) or vector3(values[i], 3.25, 1.0)
                end
                return os.clock() - start
            end
            local usual = math.min(build(ordinary), build(ordinary), build(ordinary))
            local crafted = math.min(build(colliding, true), build(colliding, true), build(colliding, true))
            assert(crafted < 10 * usual + 0.02, crafted .. ' against ' .. usual)
            "#,
        )
        .exec()
    }

    #[test]
    fn machine_operations_match_the_metamethods_and_equal_vectors_are_one_key() -> mlua::Result<()>
    {
        let lua = crate::scripting::new_vm().unwrap();
        super::register(&lua)?;
        let metatable = lua.named_registry_value::<mlua::Table>(super::METATABLE)?;
        lua.load(
            r#"
            local meta = ...
            local operators = {
                __add = function(a, b) return a + b end,
                __sub = function(a, b) return a - b end,
                __mul = function(a, b) return a * b end,
                __div = function(a, b) return a / b end,
                __pow = function(a, b) return a ^ b end,
                __unm = function(a) return -a end,
                __eq = function(a, b) return a == b end,
                __index = function(a, b) return a[b] end,
            }
            local huge, nan = math.huge, 0 / 0
            local values = {
                vector2(1.5, -2), vector2(-0.0, 0), vector3(1, 2, 3), vector3(1e38, -1e38, 1e-40),
                vector3(huge, nan, 0), vector4(1, 2, 3, 4), vector4(-0.0, 0.1, 16777217, -7),
                quat(1, 2, 3, 4), quat(0.5, 0.1, 0, -0.0), 0, -0.0, 3, 0.1, 9007199254740993, 1e300,
                'x', 'y', 'z', 'w', 'r', 'a', '1', '4', 'n', 'xy', 'zzzz', 'q', '', 1, 2, 4, 5, 2.0,
                2^32 + 1, 0x100000001, 0x80000000, 0xffffffff, 0x100000000, 0x80000001, 2^31, 2^32 - 1, 2^32,
                math.mininteger, math.maxinteger, -2^63, 2^63, math.mininteger + 1, -1, -1.0, 0.5, true, {},
            }
            local checked = 0
            for name, operator in pairs(operators) do
                for _, left in ipairs(values) do
                    for _, right in ipairs(values) do
                        local vectors = type(left) ~= 'number' and type(left) ~= 'string'
                            or name ~= '__index' and name ~= '__eq'
                        if vectors and (is_vector(left) or name ~= '__index' and is_vector(right))
                            and (name ~= '__eq' or is_vector(left) and is_vector(right))
                            and (name ~= '__unm' or is_vector(left)) then
                            local a = table.pack(pcall(operator, left, right))
                            local b = table.pack(pcall(meta[name], left, right))
                            local same_object = name == '__eq' and rawequal(left, right)
                            if a[1] and b[1] and not same_object then
                                assert(type(a[2]) == type(b[2]) and math.type(a[2]) == math.type(b[2]))
                                assert(tostring(a[2]) == tostring(b[2]), name .. tostring(left) .. tostring(right))
                            elseif not same_object then
                                assert(a[1] == b[1], name .. tostring(left) .. tostring(right))
                            end
                            checked = checked + 1
                        end
                    end
                end
            end
            assert(checked > 500)
            local keys = {}
            for round = 1, 3 do
                for i = 1, 5000 do keys[vector3(i, round, 0)] = i end
                for i = 1, 5000, 2 do keys[vector3(i, round, 0)] = nil end
                collectgarbage()
                for i = 1, 5000 do
                    assert(keys[vector3(i, round, 0)] == (i % 2 == 0 and i or nil))
                    assert(rawequal(vector3(i, 7, 0), vector3(i, 7, 0)))
                end
            end
            assert(not rawequal(vector2(1, 2), vector3(1, 2, 0)) and vector2(1, 2) ~= vector3(1, 2, 0))
            local plus, minus = vector2(0, 0), vector2(-0.0, 0)
            assert(rawequal(plus, minus) and plus == minus and 1 / plus.x == huge and 1 / minus.x == -huge)
            local zero = {[plus] = 'a', other = 1}
            zero[minus] = zero[minus] .. 'b'
            local found = 0
            for key, value in pairs(zero) do
                if key ~= 'other' then
                    found = found + 1
                    assert(value == 'ab' and 1 / key.x == huge)
                    zero[minus] = nil
                end
            end
            collectgarbage()
            assert(found == 1 and zero[plus] == nil and next(zero, 'other') == nil)
            local weak = setmetatable({}, {__mode = 'kv'})
            weak[vector3(9, 9, 9)] = vector3(8, 8, 8)
            weak[1] = vector3(7, 7, 7)
            collectgarbage()
            collectgarbage()
            assert(weak[vector3(9, 9, 9)] == vector3(8, 8, 8) and weak[1] == vector3(7, 7, 7))
            local broken = vector2(nan, 0)
            assert(broken ~= broken and broken ~= vector2(nan, 0))
            local ok, err = pcall(function() keys[broken] = 1 end)
            assert(not ok and tostring(err):find('vector index has NaN component', 1, true))
            assert(not rawequal(broken, broken) and keys[broken] == nil)
            assert(not pcall(rawset, keys, broken, 1))
            local function same(expected, ...)
                local actual = table.pack(...)
                assert(actual.n == #expected)
                for i = 1, actual.n do assert(rawequal(actual[i], expected[i])) end
            end
            local place, turn = vector3(1, 2.5, 3), quat(4, 1, 2, 3)
            same({1.0, 2.5, 3.0}, table.unpack(place))
            same({1.0, 2.5, 3.0}, place())
            for _, range in ipairs({{2}, {2, 2}, {3, 2}, {1, 4}, {0}, {nil, 2}}) do
                same({1.0, 2.5, 3.0}, table.unpack(place, range[1], range[2]))
            end
            same({4.0, 1.0, 2.0, 3.0}, table.unpack(turn))
            same({4.0, 1.0, 2.0, 3.0}, turn())
            local nothing, two = nil, vector2(1, 2)
            for message, action in pairs({
                ["attempt to perform arithmetic on a nil value (upvalue 'nothing')"] =
                    function() return nothing + place end,
                ["attempt to perform arithmetic on a vector value (upvalue 'place')"] =
                    function() return 2 ^ place end,
                ["attempt to perform arithmetic on a function value (global 'assert')"] =
                    function() return assert * place end,
                ["attempt to perform unsupported operation on a vector value (upvalue 'turn')"] =
                    function() return turn * two end,
                ["attempt to perform bitwise operation on a vector value (upvalue 'place')"] =
                    function() return ~place end,
                ["attempt to perform bitwise operation on a vector value (upvalue 'two')"] =
                    function() return two & 2.0 end,
                ["attempt to perform bitwise operation on a nil value (upvalue 'nothing')"] =
                    function() return nothing & place end,
                ["attempt to concatenate a nil value (upvalue 'nothing')"] =
                    function() return place .. nothing end,
                ["attempt to add a 'string' with a 'string'"] = function() return place + '1' end,
                ["attempt to index a vector value (upvalue 'place')"] = function() return place[4] end,
                ["attempt to mutate a vector value (upvalue 'place')"] = function() place.x = 1 end,
                ["attempt to perform unsupported operation on a vector value (upvalue 'place')"] =
                    function() return place + nil end,
                ["attempt to perform unsupported operation on a vector value (local 'copy')"] =
                    function() local copy = place return copy * vector2(1, 2) end,
            }) do
                local ok, err = pcall(action)
                assert(not ok and tostring(err):match(':%d+: (.*)') == message, err)
            end
            assert(#vector3(3, 4, 12) == 13.0 and math.type(#vector2(0, 0)) == 'float')
            "#
            .replace("is_vector(", "(function(v) return type(v):find('^vec') or type(v) == 'quat' end)(")
            .as_str(),
        )
        .call(metatable)
    }
}
