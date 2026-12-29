use std::{rc::Rc, sync::Arc};

use mlua::{Function, Lua, LuaString, Table, Value, ffi};

use super::arguments::{c_string, scalar_argument, string_argument, string_getter};
use super::convar_listeners::Listeners;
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
}

impl Writes {
    pub(super) fn new(state: SharedStartupState, owner: &str, listeners: Rc<Listeners>) -> Self {
        Self {
            state,
            owner: Rc::from(owner),
            listeners,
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
            self.listeners.notify(&name);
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
            let state = StartupState::read(&string_state);
            if let Some(value) = visible_convar(&state, &owner, c_string(&name)) {
                return lua.create_string(c_string(value)).map(Some);
            }
            drop(state);
            default
                .map(|value| {
                    let bytes = value.as_bytes();
                    let text = c_string(&bytes);
                    if text.len() == bytes.len() {
                        Ok(value)
                    } else {
                        lua.create_string(text)
                    }
                })
                .transpose()
        },
    )?;
    let int_state = Arc::clone(state);
    let owner = Rc::clone(&writes.owner);
    let get_int = lua.create_function(move |_, (name, default): (LuaString, i32)| {
        let state = StartupState::read(&int_state);
        Ok(visible_convar(&state, &owner, c_string(&name.as_bytes()))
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
        let value = visible_convar(&state, &owner, c_string(&name.as_bytes()))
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
    let (get_string, get_int, get_bool, get_float, wrapped_float_word) = crate::scripting::builtin::load!(lua, "Console variable natives", r#"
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
"#)?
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

const HIDDEN_DEFAULTS: [(&str, &str); 5] = [
    ("mumble_allowExternalConnections", "false"),
    ("mumble_disableServer", "false"),
    ("mumble_logLevel", "0"),
    ("mumble_maxClientsPerIP", "32"),
    ("sv_debugLatentEventAcks", "false"),
];

fn visible_convar<'a>(state: &'a StartupState, owner: &str, name: &[u8]) -> Option<&'a [u8]> {
    state.script_convar(owner, name).filter(|value| {
        !HIDDEN_DEFAULTS.iter().any(|(hidden, default)| {
            name.eq_ignore_ascii_case(hidden.as_bytes()) && *value == default.as_bytes()
        })
    })
}

fn read_float_bits(state: &SharedStartupState, owner: &str, name: &LuaString, default: i32) -> u32 {
    visible_convar(
        &StartupState::read(state),
        owner,
        c_string(&name.as_bytes()),
    )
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

    let (set_game_type, set_map_name, set_enhanced, set_convar, set_server_info, set_replicated) = crate::scripting::builtin::load!(lua, "Startup console variable setters", r#"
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
"#)?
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

pub(in crate::scripting) fn parse_integer(value: &[u8]) -> Option<i32> {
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
mod tests;
