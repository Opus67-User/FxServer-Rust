use std::{
    cell::Cell,
    ffi::{CStr, c_double, c_int},
};

use mlua::{Error, Function, IntoLuaMulti, Lua, LuaString, MultiValue, Result, Table, Value, ffi};

use super::natives::vectors::{location, type_name};
use crate::SERVER_START;

mod c {
    use super::{c_double, c_int};

    unsafe extern "C" {
        pub safe fn acosh(value: c_double) -> c_double;
        pub safe fn asinh(value: c_double) -> c_double;
        pub safe fn atanh(value: c_double) -> c_double;
        pub safe fn cbrt(value: c_double) -> c_double;
        pub safe fn erf(value: c_double) -> c_double;
        pub safe fn erfc(value: c_double) -> c_double;
        pub safe fn exp2(value: c_double) -> c_double;
        pub safe fn expm1(value: c_double) -> c_double;
        pub safe fn tgamma(value: c_double) -> c_double;
        pub safe fn lgamma(value: c_double) -> c_double;
        pub safe fn log1p(value: c_double) -> c_double;
        pub safe fn logb(value: c_double) -> c_double;
        pub safe fn fdim(left: c_double, right: c_double) -> c_double;
        pub safe fn hypot(left: c_double, right: c_double) -> c_double;
        pub safe fn nextafter(left: c_double, right: c_double) -> c_double;
        pub safe fn remainder(left: c_double, right: c_double) -> c_double;
        pub safe fn scalbn(value: c_double, exponent: c_int) -> c_double;
    }
}

pub(super) fn argument_error(
    lua: &Lua,
    name: &str,
    position: usize,
    expected: &str,
    args: &MultiValue,
) -> Error {
    let kind = args.get(position - 1).map_or("no value", type_name);
    detail_error(
        lua,
        name,
        position,
        &format!("{expected} expected, got {kind}"),
    )
}

fn qualified_name(lua: &Lua, name: &str) -> Option<String> {
    let function = lua
        .inspect_stack(0, |frame| {
            frame.names().name.is_none().then(|| frame.function())
        })
        .flatten()?;
    [
        "math", "os", "utf8", "debug", "string", "table", "json", "msgpack",
    ]
    .into_iter()
    .find(|library| {
        lua.globals()
            .raw_get::<Table>(*library)
            .and_then(|table| table.raw_get::<Value>(name))
            .is_ok_and(|value| value == Value::Function(function.clone()))
    })
    .map(|library| format!("{library}.{name}"))
}

fn detail_error(lua: &Lua, name: &str, position: usize, detail: &str) -> Error {
    let qualified = qualified_name(lua, name);
    let name = qualified.as_deref().unwrap_or(name);
    Error::runtime(format!(
        "{}bad argument #{position} to '{name}' ({detail})",
        location(lua, 1)
    ))
}

fn number(lua: &Lua, name: &str, position: usize, args: &MultiValue) -> Result<f64> {
    match args.get(position - 1) {
        Some(Value::Number(value)) => return Ok(*value),
        Some(Value::Integer(value)) => return Ok(*value as f64),
        Some(value @ Value::String(_)) => {
            if let Some(value) = lua.coerce_number(value.clone())? {
                return Ok(value);
            }
        }
        _ => {}
    }
    Err(argument_error(lua, name, position, "number", args))
}

pub(super) fn integer(lua: &Lua, name: &str, position: usize, args: &MultiValue) -> Result<i64> {
    let value = args.get(position - 1).cloned().unwrap_or(Value::Nil);
    if let Some(value) = lua.coerce_integer(value)? {
        return Ok(value);
    }
    number(lua, name, position, args)?;
    Err(detail_error(
        lua,
        name,
        position,
        "number has no integer representation",
    ))
}

pub(super) fn string(
    lua: &Lua,
    name: &str,
    position: usize,
    args: &MultiValue,
) -> Result<LuaString> {
    let value = args.get(position - 1);
    if let Some(value @ (Value::String(_) | Value::Integer(_) | Value::Number(_))) = value
        && let Some(text) = lua.coerce_string(value.clone())?
    {
        return Ok(text);
    }
    Err(argument_error(lua, name, position, "string", args))
}

pub(super) fn add<R: IntoLuaMulti>(
    lua: &Lua,
    library: &Table,
    name: &'static str,
    run: impl Fn(&Lua, &'static str, MultiValue) -> Result<R> + 'static,
) -> Result<()> {
    library.raw_set(
        name,
        lua.create_function(move |lua, args| run(lua, name, args))?,
    )
}

type Named<F, const N: usize> = [(&'static str, F); N];

fn register_math(lua: &Lua, globals: &Table) -> Result<()> {
    let math: Table = globals.raw_get("math")?;
    let unary: Named<fn(f64) -> f64, 15> = [
        ("acosh", |x| c::acosh(x)),
        ("asinh", |x| c::asinh(x)),
        ("atanh", |x| c::atanh(x)),
        ("cbrt", |x| c::cbrt(x)),
        ("erf", |x| c::erf(x)),
        ("erfc", |x| c::erfc(x)),
        ("exp2", |x| c::exp2(x)),
        ("expm1", |x| c::expm1(x)),
        ("gamma", |x| c::tgamma(x)),
        ("lgamma", |x| c::lgamma(x)),
        ("log1p", |x| c::log1p(x)),
        ("logb", |x| c::logb(x)),
        ("nearbyint", f64::round_ties_even),
        ("round", f64::round),
        ("trunc", f64::trunc),
    ];
    for (name, run) in unary {
        add(lua, &math, name, move |lua, name, args| {
            number(lua, name, 1, &args).map(run)
        })?;
    }
    let checks: Named<fn(f64) -> bool, 4> = [
        ("isfinite", f64::is_finite),
        ("isinf", f64::is_infinite),
        ("isnan", f64::is_nan),
        ("isnormal", f64::is_normal),
    ];
    for (name, run) in checks {
        add(lua, &math, name, move |lua, name, args| {
            number(lua, name, 1, &args).map(run)
        })?;
    }
    let binary: Named<fn(f64, f64) -> f64, 5> = [
        ("copysign", f64::copysign),
        ("fdim", |x, y| c::fdim(x, y)),
        ("hypot", |x, y| c::hypot(x, y)),
        ("nextafter", |x, y| c::nextafter(x, y)),
        ("remainder", |x, y| c::remainder(x, y)),
    ];
    for (name, run) in binary {
        add(lua, &math, name, move |lua, name, args| {
            let right = number(lua, name, 2, &args)?;
            Ok(run(number(lua, name, 1, &args)?, right))
        })?;
    }
    add(lua, &math, "scalbn", |lua, name, args| {
        let exponent = integer(lua, name, 2, &args)? as c_int;
        Ok(c::scalbn(number(lua, name, 1, &args)?, exponent))
    })?;
    math.raw_set("eps", f64::EPSILON)?;
    math.raw_set("feps", f64::from(f32::EPSILON))
}

const STOCK_UPVALUES: &CStr = c"resource.stock_upvalues";

pub(super) fn expose_upvalues(
    lua: &Lua,
    function: &Function,
    upvalues: &[(&str, Value)],
) -> Result<()> {
    let name = STOCK_UPVALUES.to_str().expect("ASCII registry name");
    let exposed = match lua.named_registry_value::<Option<Table>>(name)? {
        Some(exposed) => exposed,
        None => {
            let exposed = lua.create_table()?;
            lua.set_named_registry_value(name, &exposed)?;
            exposed
        }
    };
    let list = lua.create_table()?;
    for (name, value) in upvalues {
        list.raw_push(*name)?;
        list.raw_push(value)?;
    }
    exposed.raw_set(function, list)
}

unsafe fn push_stock_upvalue(state: *mut ffi::lua_State, index: i64) -> bool {
    unsafe {
        ffi::lua_settop(state, 2);
        if ffi::lua_getfield(state, ffi::LUA_REGISTRYINDEX, STOCK_UPVALUES.as_ptr())
            != ffi::LUA_TTABLE
        {
            ffi::lua_settop(state, 2);
            return false;
        }
        ffi::lua_pushvalue(state, 1);
        if ffi::lua_rawget(state, 3) != ffi::LUA_TTABLE {
            ffi::lua_settop(state, 2);
            return false;
        }
        ffi::lua_replace(state, 3);
        ffi::lua_settop(state, 3);
        if index < 1 || ffi::lua_rawgeti(state, 3, index.saturating_mul(2) - 1) == ffi::LUA_TNIL {
            ffi::lua_settop(state, 2);
            return true;
        }
        ffi::lua_rawgeti(state, 3, index * 2);
        ffi::lua_rotate(state, 3, -1);
        ffi::lua_settop(state, 4);
        if CStr::from_ptr(ffi::lua_tostring(state, 3)) == c"eventKey" {
            let mut upvalue = 1;
            loop {
                let name = ffi::lua_getupvalue(state, 1, upvalue);
                if name.is_null() {
                    break;
                }
                if CStr::from_ptr(name) == c"event_key" {
                    ffi::lua_replace(state, 4);
                    break;
                }
                ffi::lua_settop(state, 4);
                upvalue += 1;
            }
        }
        true
    }
}

unsafe extern "C-unwind" fn get_upvalue(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let index = ffi::luaL_checkinteger(state, 2);
        let mut script = ffi::lua_isfunction(state, 1) != 0 && ffi::lua_iscfunction(state, 1) == 0;
        if script {
            let mut info: ffi::lua_Debug = std::mem::zeroed();
            ffi::lua_pushvalue(state, 1);
            script = ffi::lua_getinfo(state, c">S".as_ptr(), &mut info) != 0
                && !CStr::from_ptr(info.source)
                    .to_str()
                    .is_ok_and(super::builtin::is_builtin);
        }
        if !script && ffi::lua_isfunction(state, 1) != 0 && push_stock_upvalue(state, index) {
            return ffi::lua_gettop(state) - 2;
        }
        if !script {
            ffi::luaL_argerror(state, 1, c"Lua function expected".as_ptr());
        }
        let name = ffi::lua_getupvalue(state, 1, c_int::try_from(index).unwrap_or(0));
        if name.is_null() {
            return 0;
        }
        ffi::lua_pushstring(state, name);
        ffi::lua_rotate(state, -2, 1);
        2
    }
}

unsafe extern "C-unwind" fn get_metatable(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let overrides = ffi::lua_upvalueindex(1);
        ffi::luaL_checkany(state, 1);
        if ffi::lua_isuserdata(state, 1) != 0 {
            ffi::lua_pushvalue(state, 1);
            if ffi::lua_rawget(state, overrides) == ffi::LUA_TTABLE {
                return 1;
            }
        }
        if ffi::lua_getmetatable(state, 1) == 0 {
            ffi::lua_pushnil(state);
            return 1;
        }
        ffi::lua_pushvalue(state, -1);
        if ffi::lua_rawget(state, overrides) == ffi::LUA_TBOOLEAN {
            ffi::lua_pushnil(state);
            return 1;
        }
        ffi::lua_settop(state, -2);
        ffi::luaL_getmetafield(state, 1, c"__metatable".as_ptr());
        1
    }
}

pub(super) fn metatable_overrides(lua: &Lua) -> Result<Table> {
    const NAME: &str = "resource.metatables";
    if let Some(overrides) = lua.named_registry_value::<Option<Table>>(NAME)? {
        return Ok(overrides);
    }
    let overrides = lua.create_table()?;
    let mode = lua.create_table()?;
    mode.raw_set("__mode", "k")?;
    overrides.set_metatable(Some(mode))?;
    let function: Function = unsafe {
        lua.exec_raw(&overrides, |state| {
            ffi::lua_pushcclosure(state, get_metatable, 1);
        })?
    };
    lua.globals().raw_set("getmetatable", function)?;
    lua.set_named_registry_value(NAME, &overrides)?;
    Ok(overrides)
}

pub(super) fn hide_metatable(lua: &Lua, sample: Value) -> Result<()> {
    let overrides = metatable_overrides(lua)?;
    unsafe {
        lua.exec_raw((overrides, sample), |state| {
            if ffi::lua_getmetatable(state, 2) != 0 {
                ffi::lua_pushboolean(state, 0);
                ffi::lua_rawset(state, 1);
            }
            ffi::lua_settop(state, 0);
        })
    }
}

fn register_debug(lua: &Lua, globals: &Table) -> Result<()> {
    let debug: Table = globals.raw_get("debug")?;
    debug.raw_set("getupvalue", unsafe { lua.create_c_function(get_upvalue)? })?;
    add(lua, &debug, "getmetatable", |lua, name, args| {
        match args.front() {
            Some(Value::Table(table)) => Ok(table.metatable()),
            Some(Value::String(_)) => Ok(lua.type_metatable::<LuaString>()),
            Some(_) => Ok(None),
            None => Err(detail_error(lua, name, 1, "value expected")),
        }
    })?;
    add(lua, &debug, "setmetatable", |lua, name, args| {
        let meta = match args.get(1) {
            Some(Value::Table(meta)) => Some(meta.clone()),
            Some(Value::Nil) => None,
            _ => return Err(argument_error(lua, name, 2, "nil or table", &args)),
        };
        match &args[0] {
            Value::Table(table) => table.set_metatable(meta)?,
            Value::String(_) => lua.set_type_metatable::<LuaString>(meta),
            Value::Integer(_) | Value::Number(_) => {
                lua.set_type_metatable::<mlua::Number>(meta);
            }
            Value::Boolean(_) => lua.set_type_metatable::<bool>(meta),
            Value::Function(_) => lua.set_type_metatable::<Function>(meta),
            _ => {
                return Err(Error::runtime(format!(
                    "{}cannot change the metatable of a {} value",
                    location(lua, 1),
                    type_name(&args[0])
                )));
            }
        }
        Ok(args[0].clone())
    })
}

fn register_os(lua: &Lua, os: &Table) -> Result<()> {
    add(lua, os, "microtime", |_, _, _| {
        Ok(SERVER_START.elapsed().as_micros() as i64)
    })?;
    add(lua, os, "nanotime", |_, _, _| {
        Ok(SERVER_START.elapsed().as_nanos() as i64)
    })?;
    for name in ["rdtsc", "rdtscp"] {
        add(lua, os, name, |_, _, _| {
            #[cfg(target_arch = "x86_64")]
            return Ok(unsafe { std::arch::x86_64::_rdtsc() } as i64);
            #[cfg(not(target_arch = "x86_64"))]
            Ok(SERVER_START.elapsed().as_nanos() as i64)
        })?;
    }
    add(lua, os, "deltatime", |lua, name, args| {
        let start = integer(lua, name, 1, &args)?;
        Ok(integer(lua, name, 2, &args)?
            .wrapping_sub(start)
            .wrapping_abs())
    })?;
    let files = Cell::new(0_u32);
    add(lua, os, "tmpname", move |_, _, _| {
        files.set(files.get().wrapping_add(1));
        Ok(format!("tmp_{}", files.get()))
    })?;
    add(lua, os, "execute", |lua, _, args| {
        if matches!(args.front(), None | Some(Value::Nil)) {
            return true.into_lua_multi(lua);
        }
        (Value::Nil, "Permission denied", 13).into_lua_multi(lua)
    })?;
    add(lua, os, "setlocale", |lua, name, args| {
        let locale = match args.front() {
            None | Some(Value::Nil) => None,
            Some(_) => Some(string(lua, name, 1, &args)?),
        };
        if !matches!(args.get(1), None | Some(Value::Nil)) {
            let category = string(lua, name, 2, &args)?;
            let known: [&[u8]; 6] = [
                b"all",
                b"collate",
                b"ctype",
                b"monetary",
                b"numeric",
                b"time",
            ];
            if !known.contains(&category.as_bytes().as_ref()) {
                let detail = format!("invalid option '{}'", category.to_string_lossy());
                return Err(detail_error(lua, name, 2, &detail));
            }
        }
        Ok(locale)
    })
}

fn utf16_length(text: &[u8], start: usize, end: usize) -> Option<i64> {
    let (mut at, mut units) = (start, 0);
    while at < end {
        let width = match text[at] {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return None,
        };
        let character = std::str::from_utf8(text.get(at..at + width)?).ok()?;
        units += character.encode_utf16().count() as i64;
        at += width;
    }
    Some(units)
}

fn register_text(lua: &Lua, globals: &Table) -> Result<()> {
    let utf8: Table = globals.raw_get("utf8")?;
    utf8.raw_set("strlenutf8", utf8.raw_get::<Function>("len")?)?;
    add(lua, &utf8, "len16", |lua, name, args| {
        let text = string(lua, name, 1, &args)?;
        let text = text.as_bytes();
        let length = text.len() as i64;
        let position = |index: usize, default: i64| -> Result<i64> {
            if matches!(args.get(index - 1), None | Some(Value::Nil)) {
                return Ok(default);
            }
            let value = integer(lua, name, index, &args)?;
            Ok(if value < 0 {
                (value + length + 1).max(0)
            } else {
                value
            })
        };
        let (start, end) = (position(2, 1)?, position(3, length)?);
        if !(1..=length + 1).contains(&start) {
            return Err(detail_error(lua, name, 2, "initial position out of bounds"));
        }
        if end > length {
            return Err(detail_error(lua, name, 3, "final position out of bounds"));
        }
        Ok(utf16_length(&text, start as usize - 1, end as usize).unwrap_or(-1))
    })?;

    let strings: Table = globals.raw_get("string")?;
    let tostring: Function = globals.raw_get("tostring")?;
    add(lua, &strings, "tostringall", move |_, _, args| {
        args.into_iter()
            .map(|value| tostring.call(value))
            .collect::<Result<MultiValue>>()
    })
}

const CLAIMED_ROUTINES: [&str; 9] = [
    "SetBoundaryRoutine",
    "SetCallRefRoutine",
    "SetDeleteRefRoutine",
    "SetDuplicateRefRoutine",
    "SetEventRoutine",
    "SetStackTraceRoutine",
    "SetTickRoutine",
    "SubmitBoundaryEnd",
    "SubmitBoundaryStart",
];

fn register_citizen(lua: &Lua, citizen: &Table) -> Result<()> {
    let ignore = lua.create_function(|_, _: MultiValue| Ok(()))?;
    for name in CLAIMED_ROUTINES {
        citizen.raw_set(name, &ignore)?;
    }
    add(lua, citizen, "LoadNative", |lua, name, args| {
        let native = string(lua, name, 1, &args)?;
        Ok(super::natives::wrapper_source(&native.as_bytes()))
    })
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    register_citizen(lua, &globals.raw_get("Citizen")?)?;
    register_math(lua, &globals)?;
    register_debug(lua, &globals)?;
    register_os(lua, &globals.raw_get("os")?)?;
    register_text(lua, &globals)?;
    add(lua, &globals, "scrub", |_, _, args| {
        Ok(args
            .into_iter()
            .map(|value| match value {
                Value::Boolean(_) | Value::Integer(_) | Value::Number(_) | Value::String(_) => {
                    value
                }
                _ => Value::Nil,
            })
            .collect::<MultiValue>())
    })?;
    let table: Table = globals.raw_get("table")?;
    table.raw_set("new", table.raw_get::<Function>("create")?)?;
    super::builtin::load!(
        lua,
        "Resource library",
        r##"
        local type, select, setmetatable, raise = type, select, setmetatable, error
        function defer(...)
            local callback = ...
            if type(callback) ~= "function" then
                local got = select("#", ...) == 0 and "no value" or type(callback)
                raise("bad argument #1 to 'defer' (function expected, got " .. got .. ")", 2)
            end
            return setmetatable({}, {__close = callback})
        end
        function string.strconcat(...)
            local count, parts = select("#", ...), {...}
            if count == 0 then return "" end
            local result = parts[count]
            for i = count - 1, 1, -1 do result = parts[i] .. result end
            return result
        end
        "##
    )?
    .call(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_the_measured_original_results() -> mlua::Result<()> {
        let lua = crate::scripting::new_vm().unwrap();
        crate::scripting::natives::vectors::register(&lua)?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        crate::scripting::runtime_helpers::register(&lua)?;
        lua.load(include_str!("library_probe.lua"))
            .set_name("=t")
            .exec()
    }
}
