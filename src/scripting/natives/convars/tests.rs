use super::*;
use std::collections::HashMap;

use crate::config::ServerConfig;

#[test]
fn decimal_float_retains_the_stock_significant_digits() {
    let midpoint = "1.000000059604644775390625";
    let integer = midpoint.replace('.', "");
    let retained_zeros = "0".repeat(767 - integer.len());
    let leading_zeros = "0".repeat(810);
    let cases = [
        (format!("{midpoint}{retained_zeros}1"), 0x3f80_0001),
        (format!("{midpoint}{retained_zeros}01"), 0x3f80_0000),
        (
            format!("-{leading_zeros}{midpoint}{retained_zeros}1"),
            0xbf80_0001,
        ),
        (
            format!(".{leading_zeros}{integer}{retained_zeros}1e811"),
            0x3f80_0001,
        ),
        (format!("{integer}{retained_zeros}1e-767"), 0x3f80_0001),
        (format!("{integer}{retained_zeros}01.99e-768"), 0x3f80_0000),
    ];
    for (input, expected) in cases {
        assert_eq!(
            parse_float(input.as_bytes()).map(f32::to_bits),
            Some(expected)
        );
    }
}

#[test]
fn decimal_float_checks_the_stock_exponent_limit_before_adjustment() {
    for (exponent, expected) in [(5200, Some(1.0)), (5201, None)] {
        let leading_zeros = "0".repeat(exponent - 1);
        let trailing_zeros = "0".repeat(exponent);
        assert_eq!(
            parse_float(format!(".{leading_zeros}1e{exponent}").as_bytes()),
            expected
        );
        assert_eq!(
            parse_float(format!("1{trailing_zeros}e-{exponent}").as_bytes()),
            expected
        );
    }
    assert_eq!(
        parse_float(b"-0e999999999").map(f32::to_bits),
        Some(0x8000_0000)
    );
}

#[test]
fn hex_float_rounds_once_to_the_stock_f32_bits() {
    let cases = [
        ("0x1.000001p0", Some(0x3f80_0000)),
        ("0x1.00000100000000000001p0", Some(0x3f80_0001)),
        ("0x1.000002ffffffffffffffp0", Some(0x3f80_0001)),
        ("0x1.000003p0", Some(0x3f80_0002)),
        ("0x1p-150", None),
        ("0x0.ffffffp-126", Some(0x0000_0000)),
        ("-0x0.ffffffp-126", Some(0x8000_0000)),
        ("0x0.ffffff000001p-126", Some(0x0200_0000)),
        ("0x1.fffffep-127", Some(0x0080_0000)),
        ("0x1.000000000000000001p-150", Some(0x0000_0001)),
        ("0x1.fffffep127", Some(0x7f7f_ffff)),
        ("0x1.ffffffp127", None),
        ("-0x0p99999999999999", Some(0x8000_0000)),
        ("-0xjunk", Some(0x8000_0000)),
    ];
    for (input, expected) in cases {
        assert_eq!(
            parse_float(input.as_bytes()).map(f32::to_bits),
            expected,
            "{input}"
        );
    }

    let long = format!("0x1{}p-1120", "0".repeat(280));
    assert_eq!(parse_float(long.as_bytes()), Some(1.0));
    let long = format!("0x{}p-1200", "f".repeat(300));
    assert_eq!(parse_float(long.as_bytes()), Some(1.0));
}

#[test]
fn special_float_values_match_stock_named_lua_results() -> mlua::Result<()> {
    let lua = Lua::new();
    let state = StartupState::new(&ServerConfig::default());
    let writes = Writes::new(state, "convar_test", Rc::default());
    register(&lua, &lua.globals(), writes)?;
    lua.load(
        r#"
local cases = {
    {"nan", 0x7fffffff},
    {"-NaN", 0xffffffff},
    {"NaN(payload)", 0x7fffffff},
    {"nan(ind)", 0xffc00000},
    {"-nan(ind)", 0xffc00000},
    {"NaN(InD)suffix", 0xffc00000},
    {"nan(indigo)", 0x7fffffff},
    {"nan(ind", 0x7fffffff},
    {"nan(snan)", 0x7fc00001},
    {"-nan(snan)", 0xffc00001},
    {"nan(snan_x)", 0x7fffffff},
    {"nan(qnan)tail", 0x7fffffff},
    {"+INF", 0x7f800000},
    {"-Infinitysuffix", 0xff800000},
    {"infi", 0x7f800000},
    {"-in", 0x41140000},
}
for _, case in ipairs(cases) do
    SetConvar("special_float", case[1])
    local value = GetConvarFloat("special_float", 9.25)
    local bits = string.unpack("<I4", string.pack("<f", value))
    assert(bits == case[2], string.format("%s: %08x", case[1], bits))
end
"#,
    )
    .exec()
}

#[test]
fn uses_stock_string_coercion_defaults_and_return_types() -> mlua::Result<()> {
    let lua = Lua::new();
    let values: HashMap<String, String> = HashMap::from([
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
        ("float_prefix".into(), " \t-1.25e2tail".into()),
        ("float_fraction".into(), ".375suffix".into()),
        ("float_bad_exponent".into(), "2e+suffix".into()),
        ("float_invalid".into(), "not-a-number".into()),
        ("float_hex".into(), "0x6".into()),
        ("float_hex_fraction".into(), "0x1.8p+2".into()),
        ("float_zero".into(), "-0".into()),
        ("float_underflow".into(), "1e-60".into()),
        ("float_subnormal".into(), "1e-44".into()),
        ("float_overflow".into(), "1e60".into()),
        ("float_nan".into(), "nan(payload)".into()),
        ("float_infinity".into(), "-infinity".into()),
    ]);
    let state = StartupState::new(&ServerConfig::default());
    for (name, value) in values {
        StartupState::write(&state).set_convar(name.as_bytes(), value.as_bytes());
    }
    let writes = Writes::new(state, "convar_test", Rc::default());
    register(&lua, &lua.globals(), writes)?;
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
assert(GetConvarInt("mumble_maxClientsPerIP", 5) == 5)
assert(GetConvar("sv_debugLatentEventAcks", "hidden") == "hidden")
assert(GetConvarInt("prefix", 5) == -22)
assert(GetConvarInt("max", 5) == 2147483647)
assert(GetConvarInt("min", 5) == -2147483648)
assert(GetConvarInt("overflow", 5) == 5)
assert(GetConvarInt("invalid", 5) == 5)
assert(GetConvarInt("hex", 5) == 0)
assert(GetConvarInt("missing", {__data = 0x100000001}) == 1)
assert(GetConvarInt("missing", 0x100000001) == 1)
assert(GetConvarInt("missing", -2147483648, {}) == -2147483648)
assert(GetConvarInt("missing", true) == 1)
assert(GetConvarInt("missing", "value") == 0x7fedcafe)
assert(GetConvarInt("missing", 1.0) == 1065353216)
assert(GetConvarInt("missing") == 0)
local strings = getmetatable("")
strings.__tostring = function() return "prefix" end
local converted = GetConvarInt("missing", 5)
local text = GetConvar("missing", "default")
strings.__tostring = nil
assert(converted == -22)
assert(text == GetConvar("prefix"))
local thread = coroutine.create(function()
    return GetConvarInt("missing", setmetatable({}, {
        __data = function() return coroutine.yield(42) end
    }))
end)
local ok, value = coroutine.resume(thread)
assert(ok and value == 42)
ok, value = coroutine.resume(thread, 99)
assert(ok and value == 99 and coroutine.status(thread) == "dead")

assert(GetConvarBool("yes", false) == 1)
assert(GetConvarBool("no", true) == false)
assert(GetConvarBool("prefix", false) == 1)
assert(GetConvarBool("invalid", true) == 1)
assert(GetConvarBool("missing", false) == false)
assert(GetConvarBool("missing") == false)
assert(GetConvarBool("missing", 2) == 2)
assert(GetConvarBool("missing", 256) == false)
assert(GetConvarBool("invalid", -1) == 255)

local prefix = "native 00000000935c0ab2: "
local function assert_error(expected, name, default)
    local ok, message = pcall(GetConvarInt, name, default)
    assert(not ok and message == expected, tostring(message))
end

assert_error(prefix .. "invalid lua type: function", nil, function() end)
assert_error(prefix .. "invalid table argument", "yes", {})
local original_format = string.format
string.format = function() error("unexpected formatter lookup") end
local ok, message = pcall(GetConvarBool, nil, {})
assert(not ok and message == "native 000000007e8ebfe5: invalid table argument", tostring(message))
assert_error(prefix .. "invalid table argument", nil, {})
string.format = original_format
assert_error(prefix .. "invalid lua type in __data", "yes", setmetatable({}, {__data = {}}))
local marker = {}
local wrapped = setmetatable({}, {
    __metatable = false,
    __data = function() error(marker, 0) end,
})
assert_error(marker, nil, wrapped)
assert(GetConvarInt("missing", setmetatable({__data = false}, {
    __data = function() error("raw field must take precedence") end,
})) == 0)

assert(GetConvarFloat("float_prefix", 8) == -125)
assert(GetConvarFloat("float_fraction", 8) == 0.375)
assert(GetConvarFloat("float_bad_exponent", 8) == 2)
assert(GetConvarFloat("float_invalid", 8.5) == 8.5)
assert(GetConvarFloat("missing", 1.1) == 1.1000000238418579)
assert(GetConvarFloat("missing", {__data = 1.0}) == 1)
assert(GetConvarFloat("missing") == 0)
assert(GetConvarFloat("float_hex", 9) == 6)
assert(GetConvarFloat("float_hex_fraction", 9) == 6)
assert(GetConvarFloat("float_zero", 9) == 0 and 1 / GetConvarFloat("float_zero", 9) == -math.huge)
assert(GetConvarFloat("float_underflow", 9.25) == 9.25)
assert(GetConvarFloat("float_subnormal", 9) > 0)
assert(GetConvarFloat("float_overflow", 9.25) == 9.25)
assert(GetConvarFloat("float_nan", 9) ~= GetConvarFloat("float_nan", 9))
assert(GetConvarFloat("float_infinity", 9) == -math.huge)
assert(GetConvarFloat("missing", 1) == 1.401298464324817e-45)

for _, pair in ipairs({
    {GetConvar, "000000006ccd2564"},
    {GetConvarInt, "00000000935c0ab2"},
    {GetConvarBool, "000000007e8ebfe5"},
    {GetConvarFloat, "00000000009e666d"},
}) do
    local ok, message = pcall(pair[1], nil)
    assert(not ok and message == "native " .. pair[2] .. ": Argument at index 0 was null.")
end

assert(SetGameType("game_type\0ignored") == false)
assert(GetConvar("gametype") == "game_type")
assert(SetMapName(true) == false)
assert(GetConvar("mapname") == "true")
assert(SetConvar("mixed_case", setmetatable({}, {__tostring = function() return "coerced" end})) == false)
assert(GetConvar("MIXED_CASE") == "coerced")
assert(SetConvar("nul_name\0ignored", "nul_value\0ignored") == false)
assert(GetConvar("nul_name") == "nul_value")
assert(SetConvar("binary_value", "\255byte") == false)
assert(GetConvar("binary_value") == "\255byte")
assert(SetConvarServerInfo("NativePublic", "registered") == false)
assert(GetConvar("nativepublic") == "registered")
assert(SetConvar("NativePublic", "updated") == false)
assert(GetConvar("nativepublic") == "updated")
assert(SetConvar("private_only", "private") == false)
assert(GetConvar("private_only") == "private")

local function assert_setter_error(expected, callback, ...)
    local ok, message = pcall(callback, ...)
    assert(not ok and message == expected, tostring(message))
end

assert_setter_error("native 00000000f90b7469: Argument at index 0 was null.", SetGameType)
assert_setter_error("native 00000000b7ba82dc: Argument at index 0 was null.", SetMapName, false)
assert_setter_error("native 00000000341b16d2: Argument at index 1 was null.", SetConvar, "missing_value")
assert_setter_error("native 000000009338d547: Argument at index 1 was null.", SetConvarServerInfo, "missing_public")
"#,
        )
        .exec()
}
