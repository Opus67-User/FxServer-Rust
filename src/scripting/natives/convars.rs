use std::{rc::Rc, sync::Arc};

use mlua::{Function, Lua, LuaString, Table, Value, ffi};

use super::arguments::{c_string, scalar_argument, string_argument, string_getter};
use super::{convar_listeners::Listeners, references::References};
use crate::config::{ConvarMode, SharedStartupState, StartupState, console_decimal};

const WINDOWS_DECIMAL_SIGNIFICAND_DIGITS: usize = 768;
const WINDOWS_DECIMAL_EXPONENT_LIMIT: i32 = 5200;

unsafe extern "C-unwind" {
    fn fxserver_new_numeric_getter(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

pub(super) struct FloatWordBindings {
    pub(super) direct: Function,
    pub(super) wrapped: Function,
}

pub(super) type DirectBindings = Vec<(i64, Function)>;

#[derive(Clone)]
pub(super) struct Writes {
    state: SharedStartupState,
    owner: Rc<str>,
    listeners: Rc<Listeners>,
    references: Rc<References>,
}

impl Writes {
    pub(super) fn new(
        state: SharedStartupState,
        owner: &str,
        listeners: Rc<Listeners>,
        references: Rc<References>,
    ) -> Self {
        Self {
            state,
            owner: Rc::from(owner),
            listeners,
            references,
        }
    }

    fn set(&self, name: &[u8], value: &[u8], mode: ConvarMode) -> bool {
        let changed = {
            let mut state = StartupState::write(&self.state);
            state
                .update_convar(name, value, mode)
                .filter(|name| state.can_read_convar(Some(&self.owner), name))
        };
        if let Some(name) = changed {
            self.listeners
                .notify(&self.references, Some(&self.owner), &name);
        }
        false
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    writes: Writes,
) -> mlua::Result<(DirectBindings, FloatWordBindings)> {
    let state = &writes.state;
    let owner = Rc::clone(&writes.owner);
    let string_state = Arc::clone(state);
    let get_string = lua.create_function(
        move |lua, (name, default): (LuaString, Option<LuaString>)| {
            let name = name.as_bytes();
            let default = default.as_ref().map(LuaString::as_bytes);
            let state = StartupState::read(&string_state);
            let value = state
                .script_convar(&owner, c_string(&name))
                .or(default.as_deref());
            value
                .map(|value| lua.create_string(c_string(value)))
                .transpose()
        },
    )?;
    let int_state = Arc::clone(state);
    let owner = Rc::clone(&writes.owner);
    let get_int = lua.create_function(move |_, (name, default): (LuaString, i32)| {
        let state = StartupState::read(&int_state);
        Ok(state
            .script_convar(&owner, c_string(&name.as_bytes()))
            .and_then(parse_integer)
            .unwrap_or(default))
    })?;
    let float_state = Arc::clone(state);
    let owner = Rc::clone(&writes.owner);
    let get_float = lua.create_function(move |_, (name, default): (LuaString, i32)| {
        Ok(f32::from_bits(read_float_bits(
            &float_state,
            &owner,
            &name,
            default,
        )))
    })?;
    let float_state = Arc::clone(state);
    let owner = Rc::clone(&writes.owner);
    let get_float_word = lua.create_function(move |_, (name, default): (LuaString, i32)| {
        Ok(read_float_bits(&float_state, &owner, &name, default) as i32)
    })?;
    let bool_state = Arc::clone(state);
    let owner = Rc::clone(&writes.owner);
    let get_bool = lua.create_function(move |_, (name, default): (LuaString, i32)| {
        let state = StartupState::read(&bool_state);
        let value = state
            .script_convar(&owner, c_string(&name.as_bytes()))
            .and_then(parse_integer)
            .map_or(default as u8, |value| u8::from(value != 0));
        Ok(if value == 0 {
            Value::Boolean(false)
        } else {
            Value::Integer(i64::from(value))
        })
    })?;

    let direct = vec![
        (0x6ccd_2564_i64, get_string.clone()),
        (0x935c_0ab2, get_int.clone()),
        (0x7e8e_bfe5, get_bool.clone()),
        (0x009e_666d, get_float.clone()),
    ];
    let (get_string, get_int, get_bool, get_float, wrapped_float_word) = lua
        .load(
            r#"
local get_string, get_int, get_bool, get_float, get_float_word, native_string, native_int, native_bool, native_float, numeric, strings = ...
local fail = error

local function wrap(getter, hash, convert_default)
    local null_name = "native " .. hash .. ": Argument at index 0 was null."
    return function(name, default)
        name = native_string(name)
        default = convert_default(default)
        if name == nil then fail(null_name, 0) end
        return getter(name, default)
    end
end

return strings(wrap(get_string, "000000006ccd2564", native_string), get_string, 2),
    numeric(wrap(get_int, "00000000935c0ab2", native_int), get_int),
    numeric(wrap(get_bool, "000000007e8ebfe5", native_bool), get_bool),
    numeric(wrap(get_float, "00000000009e666d", native_float), get_float),
    wrap(get_float_word, "00000000009e666d", native_float)
"#,
        )
        .set_name("Console variable natives")
        .call::<(Function, Function, Function, Function, Function)>((
            get_string,
            get_int,
            get_bool,
            get_float,
            get_float_word.clone(),
            string_argument(lua)?,
            scalar_argument(lua, 0x935c_0ab2)?,
            scalar_argument(lua, 0x7e8e_bfe5)?,
            scalar_argument(lua, 0x009e_666d)?,
            unsafe { lua.create_c_function(fxserver_new_numeric_getter)? },
            string_getter(lua)?,
        ))?;

    globals.raw_set("GetConvar", get_string)?;
    globals.raw_set("GetConvarInt", get_int)?;
    globals.raw_set("GetConvarBool", get_bool)?;
    globals.raw_set("GetConvarFloat", get_float)?;

    register_setters(lua, globals, writes)?;
    Ok((
        direct,
        FloatWordBindings {
            direct: get_float_word,
            wrapped: wrapped_float_word,
        },
    ))
}

fn read_float_bits(state: &SharedStartupState, owner: &str, name: &LuaString, default: i32) -> u32 {
    StartupState::read(state)
        .script_convar(owner, c_string(&name.as_bytes()))
        .and_then(parse_float)
        .map_or(default as u32, f32::to_bits)
}

fn register_setters(lua: &Lua, globals: &Table, writes: Writes) -> mlua::Result<()> {
    let game_type = writes.clone();
    let set_game_type = lua.create_function(move |_, value: LuaString| {
        Ok(game_type.set(b"gametype", c_string(&value.as_bytes()), ConvarMode::Plain))
    })?;
    let map_name = writes.clone();
    let set_map_name = lua.create_function(move |_, value: LuaString| {
        Ok(map_name.set(b"mapname", c_string(&value.as_bytes()), ConvarMode::Plain))
    })?;
    let enhanced = writes.clone();
    let set_enhanced = lua.create_function(move |_, enabled: i32| {
        Ok(enhanced.set(
            b"sv_enhancedHostSupport",
            if enabled as u8 != 0 {
                b"true"
            } else {
                b"false"
            },
            ConvarMode::Plain,
        ))
    })?;
    let make_setter = |mode| {
        let writes = writes.clone();
        lua.create_function(move |_, (name, value): (LuaString, LuaString)| {
            Ok(writes.set(
                c_string(&name.as_bytes()),
                c_string(&value.as_bytes()),
                mode,
            ))
        })
    };
    let set_convar = make_setter(ConvarMode::Plain)?;
    let set_server_info = make_setter(ConvarMode::ServerInfo)?;
    let set_replicated = make_setter(ConvarMode::Replicated)?;

    let (set_game_type, set_map_name, set_enhanced, set_convar, set_server_info, set_replicated) = lua
        .load(
            r#"
local set_game_type, set_map_name, set_enhanced, set_convar, set_server_info, set_replicated, native_string, native_scalar = ...
local fail = error

local function string_argument(native, hash, count)
    local prefix = "native " .. hash .. ": "
    return function(...)
        local arguments = table.pack(...)
        for index = 1, count do
            arguments[index] = native_string(arguments[index])
            if arguments[index] == nil then
                fail(prefix .. "Argument at index " .. (index - 1) .. " was null.", 0)
            end
        end
        return native(table.unpack(arguments, 1, count))
    end
end

return string_argument(set_game_type, "00000000f90b7469", 1),
    string_argument(set_map_name, "00000000b7ba82dc", 1),
    function(value) return set_enhanced(native_scalar(value)) end,
    string_argument(set_convar, "00000000341b16d2", 2),
    string_argument(set_server_info, "000000009338d547", 2),
    string_argument(set_replicated, "00000000f292858c", 2)
"#,
        )
        .set_name("Startup console variable setters")
        .call::<(Function, Function, Function, Function, Function, Function)>(
            (
                set_game_type,
                set_map_name,
                set_enhanced,
                set_convar,
                set_server_info,
                set_replicated,
                string_argument(lua)?,
                scalar_argument(lua, 0xf97b_1c93)?,
            ),
        )?;

    globals.raw_set("SetGameType", set_game_type)?;
    globals.raw_set("SetMapName", set_map_name)?;
    globals.raw_set("EnableEnhancedHostSupport", set_enhanced)?;
    globals.raw_set("SetConvar", set_convar)?;
    globals.raw_set("SetConvarReplicated", set_replicated)?;
    globals.raw_set("SetConvarServerInfo", set_server_info)
}

fn parse_integer(value: &[u8]) -> Option<i32> {
    if value.eq_ignore_ascii_case(b"true") {
        return Some(1);
    }
    if value.eq_ignore_ascii_case(b"false") {
        return Some(0);
    }

    console_decimal(value)
}

pub(in crate::scripting) fn parse_float(value: &[u8]) -> Option<f32> {
    let value = match std::str::from_utf8(value) {
        Ok(value) => value,
        Err(error) => std::str::from_utf8(&value[..error.valid_up_to()]).ok()?,
    };
    let value = value.trim_start_matches(|ch| matches!(ch, '\x09'..='\x0d' | ' '));
    let bytes = value.as_bytes();
    let sign_len = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let unsigned = &value[sign_len..];
    let with_sign = |number: f32| {
        if bytes.first() == Some(&b'-') {
            -number
        } else {
            number
        }
    };
    if let Some(prefix) = unsigned.as_bytes().get(..3) {
        if prefix.eq_ignore_ascii_case(b"nan") {
            let payload = &unsigned.as_bytes()[3..];
            let bits = if payload
                .get(..5)
                .is_some_and(|tag| tag.eq_ignore_ascii_case(b"(ind)"))
            {
                0xffc0_0000
            } else {
                let magnitude = if payload
                    .get(..6)
                    .is_some_and(|tag| tag.eq_ignore_ascii_case(b"(snan)"))
                {
                    0x7f80_0001
                } else {
                    0x7fff_ffff
                };
                magnitude | (u32::from(bytes.first() == Some(&b'-')) << 31)
            };
            return Some(f32::from_bits(bits));
        }
        if prefix.eq_ignore_ascii_case(b"inf") {
            return Some(with_sign(f32::INFINITY));
        }
    }
    if let Some(hex) = unsigned
        .strip_prefix("0x")
        .or_else(|| unsigned.strip_prefix("0X"))
    {
        return parse_hex_float(hex).map(with_sign);
    }

    let mut end = sign_len;
    let mut digits = 0;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
        digits += 1;
    }
    let integer_end = end;
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    let significand_end = end;
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let exponent_start = end;
        end += 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let exponent_digits_start = end;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if exponent_digits_start == end {
            end = exponent_start;
        }
    }
    let is_zero_literal = value[..significand_end]
        .bytes()
        .all(|byte| !byte.is_ascii_digit() || byte == b'0');
    if is_zero_literal {
        return Some(with_sign(0.0));
    }

    let exponent = &value[significand_end..end];
    if let Some(exponent_digits) = exponent.get(1..)
        && !exponent_digits.parse::<i32>().is_ok_and(|value| {
            (-WINDOWS_DECIMAL_EXPONENT_LIMIT..=WINDOWS_DECIMAL_EXPONENT_LIMIT).contains(&value)
        })
    {
        return None;
    }

    let value = &value[..end];
    let parsed = if digits > WINDOWS_DECIMAL_SIGNIFICAND_DIGITS {
        parse_long_decimal(value, integer_end, significand_end)?
    } else {
        value.parse::<f32>().ok()?
    };
    (parsed.is_finite() && parsed != 0.0).then_some(parsed)
}

fn parse_long_decimal(value: &str, integer_end: usize, significand_end: usize) -> Option<f32> {
    let first_discarded = value[..significand_end]
        .bytes()
        .enumerate()
        .filter(|(_, byte)| byte.is_ascii_digit())
        .skip_while(|(_, byte)| *byte == b'0')
        .nth(WINDOWS_DECIMAL_SIGNIFICAND_DIGITS);
    let Some((cutoff, _)) = first_discarded else {
        return value.parse().ok();
    };

    let discarded_integer_digits = integer_end.saturating_sub(cutoff);
    let mut rounded = String::from(&value[..cutoff]);
    rounded.extend(std::iter::repeat_n('0', discarded_integer_digits));
    rounded.push_str(&value[significand_end..]);
    rounded.parse().ok()
}

fn parse_hex_float(value: &str) -> Option<f32> {
    let mut leading = 0_u32;
    let mut discarded_nibbles = 0_i64;
    let mut discarded_nonzero = false;
    let mut fractional_nibbles = 0_i64;
    let mut has_point = false;
    let mut suffix = "";
    for (index, byte) in value.bytes().enumerate() {
        if byte == b'.' && !has_point {
            has_point = true;
            continue;
        }
        let Some(digit) = char::from(byte).to_digit(16) else {
            suffix = &value[index..];
            break;
        };
        if has_point {
            fractional_nibbles += 1;
        }
        if leading <= 0x00ff_ffff {
            leading = (leading << 4) | digit;
        } else {
            discarded_nibbles += 1;
            discarded_nonzero |= digit != 0;
        }
    }

    if leading == 0 {
        return Some(0.0);
    }

    if !discarded_nonzero {
        let trailing_nibbles = leading.trailing_zeros() / 4;
        leading >>= trailing_nibbles * 4;
        discarded_nibbles += i64::from(trailing_nibbles);
    }

    let bit_count = u32::BITS - leading.leading_zeros();
    let exponent = parse_hex_exponent(suffix)
        .saturating_add((discarded_nibbles - fractional_nibbles).saturating_mul(4))
        .saturating_add(i64::from(bit_count) - 1);
    if !(-150..=127).contains(&exponent) {
        return None;
    }

    let precision = (exponent + 150).min(24) as u32;
    let rounded = if bit_count <= precision {
        leading << (precision - bit_count)
    } else {
        let shift = bit_count - precision;
        let leading = u64::from(leading);
        let kept = (leading >> shift) as u32;
        let remainder = leading & ((1 << shift) - 1);
        let halfway = 1 << (shift - 1);
        let round_up =
            remainder > halfway || (remainder == halfway && (discarded_nonzero || kept & 1 != 0));
        kept + u32::from(round_up)
    };

    if exponent == -127 && rounded == 0x0080_0000 {
        return Some(f32::from_bits((bit_count - 24) << 23));
    }
    let exponent_bits = (exponent + 126).max(0) as u32;
    let bits = (exponent_bits << 23) + rounded;
    (bits != 0 && bits < f32::INFINITY.to_bits()).then(|| f32::from_bits(bits))
}

fn parse_hex_exponent(suffix: &str) -> i64 {
    let Some(exponent) = suffix.strip_prefix(['p', 'P']) else {
        return 0;
    };
    let negative = exponent.starts_with('-');
    let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    let magnitude = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0_i64, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(i64::from(digit - b'0'))
        });
    if negative { -magnitude } else { magnitude }
}

#[cfg(test)]
mod tests {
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
        let writes = Writes::new(state, "convar_test", Rc::default(), Rc::default());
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
        let writes = Writes::new(state, "convar_test", Rc::default(), Rc::default());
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
}
