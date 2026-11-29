use std::{collections::HashMap, rc::Rc};

use mlua::{Function, Lua, LuaString, Table, Value};

use super::arguments::scalar_slot;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    variables: Rc<HashMap<String, String>>,
) -> mlua::Result<()> {
    let string_vars = Rc::clone(&variables);
    let get_string = lua.create_function(
        move |lua, (name, default): (LuaString, Option<LuaString>)| {
            let name = name.as_bytes();
            let default = default.as_ref().map(LuaString::as_bytes);
            let value = lookup(&string_vars, &name)
                .map(str::as_bytes)
                .or(default.as_deref());
            value
                .map(|value| lua.create_string(c_string(value)))
                .transpose()
        },
    )?;
    let int_vars = Rc::clone(&variables);
    let get_int = lua.create_function(move |_, (name, default): (LuaString, Value)| {
        let default = scalar_slot(default, 0x935c_0ab2)?;
        Ok(lookup(&int_vars, &name.as_bytes())
            .and_then(parse_integer)
            .unwrap_or(default))
    })?;
    let get_bool = lua.create_function(move |_, (name, default): (LuaString, Value)| {
        let default = scalar_slot(default, 0x7e8e_bfe5)? as u8 != 0;
        let value = lookup(&variables, &name.as_bytes())
            .and_then(parse_integer)
            .map_or(default, |value| value != 0);
        Ok(if value {
            Value::Integer(1)
        } else {
            Value::Boolean(false)
        })
    })?;

    let (get_string, get_int, get_bool) = lua
        .load(
            r#"
local get_string, get_int, get_bool = ...
local stringify, fail = tostring, error

local function native_string(value)
    if value == 0 or not value then return nil end
    return stringify(value)
end

local function wrap(getter, hash, string_default)
    local null_name = "native " .. hash .. ": Argument at index 0 was null."
    return function(name, default)
        name = native_string(name)
        if string_default then default = native_string(default) end
        if name == nil then fail(null_name, 0) end
        return getter(name, default)
    end
end

return wrap(get_string, "000000006ccd2564", true),
    wrap(get_int, "00000000935c0ab2", false),
    wrap(get_bool, "000000007e8ebfe5", false)
"#,
        )
        .set_name("Console variable natives")
        .call::<(Function, Function, Function)>((get_string, get_int, get_bool))?;

    globals.raw_set("GetConvar", get_string)?;
    globals.raw_set("GetConvarInt", get_int)?;
    globals.raw_set("GetConvarBool", get_bool)
}

fn c_string(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

fn lookup<'a>(variables: &'a HashMap<String, String>, name: &[u8]) -> Option<&'a str> {
    let name = std::str::from_utf8(c_string(name)).ok()?;
    let value = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        variables.get(&name.to_ascii_lowercase())
    } else {
        variables.get(name)
    };
    value.map(String::as_str)
}

fn parse_integer(value: &str) -> Option<i32> {
    if value.eq_ignore_ascii_case("true") {
        return Some(1);
    }
    if value.eq_ignore_ascii_case("false") {
        return Some(0);
    }

    // std::stoi in the reference server accepts a signed decimal prefix.
    let value = value.trim_start_matches(|ch| matches!(ch, '\x09'..='\x0d' | ' '));
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let consumed = digits.bytes().take_while(u8::is_ascii_digit).count();
    let sign = value.len() - digits.len();
    value[..sign + consumed].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_stock_string_coercion_defaults_and_return_types() -> mlua::Result<()> {
        let lua = Lua::new();
        let values = HashMap::from([
            ("case_test".into(), "Mixed Case".into()),
            ("binary_text".into(), "head\0tail".into()),
            ("yes".into(), "TRUE".into()),
            ("no".into(), "FaLsE".into()),
            ("prefix".into(), "\x0b  -22suffix".into()),
            ("max".into(), "+2147483647suffix".into()),
            ("min".into(), "-2147483648suffix".into()),
            ("overflow".into(), "2147483648".into()),
            ("invalid".into(), "true suffix".into()),
            ("hex".into(), "0x16".into()),
        ]);
        register(&lua, &lua.globals(), Rc::new(values))?;
        lua.load(
            r#"
assert(GetConvar("CASE_TEST\0ignored", false) == "Mixed Case")
assert(GetConvar("binary_text", "unknown") == "head")
assert(GetConvar("missing", "first\0second") == "first")
assert(GetConvar("missing", "\255byte") == "\255byte")
assert(GetConvar("missing", 17) == "17")
assert(GetConvar("missing", true) == "true")
assert(GetConvar("missing", 0) == nil)
assert(GetConvar("missing") == nil)
assert(GetConvar("missing", "") == "")
assert(GetConvar(setmetatable({}, {__tostring = function() return "case_test" end})) == "Mixed Case")

assert(GetConvarInt("YES", 5) == 1)
assert(GetConvarInt("no", 5) == 0)
assert(GetConvarInt("prefix", 5) == -22)
assert(GetConvarInt("max", 5) == 2147483647)
assert(GetConvarInt("min", 5) == -2147483648)
assert(GetConvarInt("overflow", 5) == 5)
assert(GetConvarInt("invalid", 5) == 5)
assert(GetConvarInt("hex", 5) == 0)
assert(GetConvarInt("missing", {__data = 0x100000001}) == 1)
assert(GetConvarInt("missing", 1.0) == 1065353216)
assert(GetConvarInt("missing") == 0)

assert(GetConvarBool("yes", false) == 1)
assert(GetConvarBool("no", true) == false)
assert(GetConvarBool("prefix", false) == 1)
assert(GetConvarBool("invalid", true) == 1)
assert(GetConvarBool("missing", false) == false)
assert(GetConvarBool("missing") == false)

for _, pair in ipairs({
    {GetConvar, "000000006ccd2564"},
    {GetConvarInt, "00000000935c0ab2"},
    {GetConvarBool, "000000007e8ebfe5"},
}) do
    local ok, message = pcall(pair[1], nil)
    assert(not ok and message == "native " .. pair[2] .. ": Argument at index 0 was null.")
end
"#,
        )
        .exec()
    }
}
