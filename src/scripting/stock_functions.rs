use std::ffi::c_int;

use mlua::{Function, Lua, Result, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn fxserver_pcall(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_xpcall(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_resume(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_checked(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_wait(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_noop(state: *mut ffi::lua_State) -> c_int;
    pub(super) fn fxserver_error_handler(state: *mut ffi::lua_State) -> c_int;
}

const BASE: &str = "resource.base_functions";

const CHECKS: [(&str, &str, &str); 43] = [
    ("", "ipairs", "a"),
    ("", "next", "v"),
    ("", "pairs", "a"),
    ("", "each", "a"),
    ("", "rawget", "va"),
    ("", "rawlen", "l"),
    ("", "type", "a"),
    ("", "load", "c"),
    ("table", "clear", "t"),
    ("table", "wipe", "t"),
    ("table", "clone", "t"),
    ("table", "type", "a"),
    ("table", "create", "i"),
    ("table", "new", "i"),
    ("string", "strsplit", "ss"),
    ("string", "strjoin", "s"),
    ("coroutine", "create", "f"),
    ("coroutine", "wrap", "f"),
    ("os", "createdir", "s"),
    ("os", "remove", "s"),
    ("os", "rename", "ss"),
    ("os", "getenv", "s"),
    ("io", "open", "s"),
    ("io", "readdir", "s"),
    ("io", "popen", "s"),
    ("io", "type", "a"),
    ("io", "close", "h"),
    ("json", "decode", "p"),
    ("json", "getoption", "s"),
    ("json", "setoption", "s"),
    ("msgpack", "extend", "t"),
    ("msgpack", "extend_get", "i"),
    ("msgpack", "getoption", "s"),
    ("msgpack", "setoption", "s"),
    ("msgpack", "gettype", "k"),
    ("msgpack", "settype", "k"),
    ("msgpack", "set_array", "s"),
    ("msgpack", "set_integer", "s"),
    ("msgpack", "set_number", "s"),
    ("msgpack", "set_string", "s"),
    ("msgpack", "next", ""),
    ("msgpack", "unpack", ""),
    ("msgpack", "pack", ""),
];

pub(super) fn remember_base(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let base = lua.create_table()?;
    for name in ["ipairs", "next", "pairs", "rawget", "rawlen", "type"] {
        base.raw_set(name, globals.raw_get::<Function>(name)?)?;
    }
    base.raw_set("each", globals.raw_get::<Function>("pairs")?)?;
    lua.set_named_registry_value(BASE, base)
}

pub(super) fn wait(lua: &Lua) -> Result<Function> {
    unsafe { lua.create_c_function(fxserver_wait) }
}

pub(super) fn noop(lua: &Lua) -> Result<Function> {
    unsafe { lua.create_c_function(fxserver_noop) }
}

pub(super) fn resume(
    lua: &Lua,
    (error_value, base, detached, finish): (Function, Function, Table, Function),
) -> Result<Function> {
    unsafe {
        lua.exec_raw((error_value, base, detached, finish), |state| {
            ffi::lua_pushcclosure(state, fxserver_resume, 4);
        })
    }
}

fn checked(
    lua: &Lua,
    function: &Function,
    kinds: &str,
    base: Option<Function>,
    first_result: Option<Function>,
) -> Result<Function> {
    unsafe {
        lua.exec_raw((function, kinds, base, first_result), |state| {
            ffi::lua_pushcclosure(state, fxserver_checked, 4);
        })
    }
}

pub(super) fn install(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    globals.raw_set("_VERSION", "LuaGLM 5.4")?;
    let base: Table = lua.named_registry_value(BASE)?;
    let replaced = lua.create_table()?;
    let loaded: Table = lua.named_registry_value("_LOADED")?;
    for library in ["os", "io", "debug", "coroutine", "json", "msgpack"] {
        loaded.raw_set(library, globals.raw_get::<Value>(library)?)?;
    }
    for (library, name, kinds) in CHECKS {
        let table = if library.is_empty() {
            globals.clone()
        } else {
            let Some(table) = globals.raw_get::<Option<Table>>(library)? else {
                continue;
            };
            table
        };
        let Value::Function(function) = table.raw_get::<Value>(name)? else {
            continue;
        };
        if let Some(existing) = replaced.raw_get::<Option<Function>>(&function)? {
            table.raw_set(name, existing)?;
            continue;
        }
        let direct = library
            .is_empty()
            .then(|| base.raw_get::<Option<Function>>(name))
            .transpose()?
            .flatten();
        let next = matches!(name, "pairs" | "each")
            .then(|| globals.raw_get::<Function>("next"))
            .transpose()?;
        let function_checked = checked(lua, &function, kinds, direct, next)?;
        replaced.raw_set(function, &function_checked)?;
        table.raw_set(name, function_checked)?;
    }
    let wrappers: Table = lua.named_registry_value("resource.traceback.wrappers")?;
    let error_value = lua.create_function(super::error_value)?;
    for (name, function) in [
        (
            "pcall",
            fxserver_pcall as unsafe extern "C-unwind" fn(_) -> _,
        ),
        ("xpcall", fxserver_xpcall),
    ] {
        let function: Function = unsafe {
            lua.exec_raw(&error_value, |state| {
                ffi::lua_pushcclosure(state, function, 1);
            })?
        };
        wrappers.raw_set(&function, name)?;
        wrappers.raw_set(name, &function)?;
        globals.raw_set(name, function)?;
    }
    Ok(())
}
