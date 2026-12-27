use std::ffi::c_int;

use mlua::{Function, Lua, Result, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn fxserver_pcall(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_xpcall(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_resume(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_checked(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_wait(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_submit(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_run_thread(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_create_thread_now(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_getinfo(state: *mut ffi::lua_State) -> c_int;
    pub(super) fn fxserver_error_handler(state: *mut ffi::lua_State) -> c_int;
}

const BASE: &str = "resource.base_functions";

const CHECKS: [(&str, &str, &str); 41] = [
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

pub(super) fn submit(lua: &Lua, start: bool) -> Result<Function> {
    unsafe {
        lua.exec_raw(start, |state| {
            ffi::lua_pushcclosure(state, fxserver_submit, 1)
        })
    }
}

pub(super) fn get_info(lua: &Lua, general: Function) -> Result<Function> {
    unsafe {
        lua.exec_raw(general, |state| {
            ffi::lua_pushcclosure(state, fxserver_getinfo, 1)
        })
    }
}

pub(super) fn run_thread(lua: &Lua, running: &Table, suspended: &Function) -> Result<Function> {
    unsafe {
        lua.exec_raw((running, suspended), |state| {
            ffi::lua_pushcclosure(state, fxserver_run_thread, 2);
        })
    }
}

pub(super) fn create_thread_now(
    lua: &Lua,
    running: &Table,
    suspended: &Function,
    boundary: &Table,
) -> Result<Function> {
    unsafe {
        lua.exec_raw((running, suspended, boundary), |state| {
            ffi::lua_pushcclosure(state, fxserver_create_thread_now, 3);
        })
    }
}

pub(super) fn resume(lua: &Lua, functions: (Function, Function)) -> Result<Function> {
    unsafe {
        lua.exec_raw(functions, |state| {
            ffi::lua_pushcclosure(state, fxserver_resume, 2);
        })
    }
}

fn is_function(function: &Function, expected: ffi::lua_CFunction) -> bool {
    function.weak_lua().try_upgrade().is_some_and(|lua| unsafe {
        let mut matches = false;
        lua.exec_raw::<()>(function, |state| {
            matches = ffi::lua_tocfunction(state, 1)
                .is_some_and(|pointer| std::ptr::fn_addr_eq(pointer, expected));
            ffi::lua_settop(state, 0);
        })
        .is_ok()
            && matches
    })
}

pub(super) fn is_wrapper(function: &Function) -> bool {
    [fxserver_checked as ffi::lua_CFunction, fxserver_getinfo]
        .into_iter()
        .chain(super::msgpack::fast::WRAPPERS)
        .any(|wrapper| is_function(function, wrapper))
}

fn checked(
    lua: &Lua,
    function: &Function,
    kinds: &str,
    base: Option<Function>,
    first_result: Option<Function>,
    fast: i64,
) -> Result<Function> {
    unsafe {
        lua.exec_raw((function, kinds, base, first_result, fast), |state| {
            ffi::lua_pushcclosure(state, fxserver_checked, 5);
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
        let fast = match (library, name) {
            ("", "type") => 1,
            ("", "rawget") => 2,
            ("", "next") => 3,
            ("", "pairs") => 4,
            ("", "ipairs") => 5,
            _ => 0,
        };
        let function_checked = checked(lua, &function, kinds, direct, next, fast)?;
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
