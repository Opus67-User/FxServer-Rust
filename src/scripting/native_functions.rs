use std::{
    any::Any,
    ffi::{CStr, c_int},
    rc::Rc,
};

use mlua::{Function, LightUserData, Lua, Result, Table, Value, ffi};

unsafe extern "C-unwind" {
    fn fxserver_compact_table(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_finalize_tables(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_noop(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_defer(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_strconcat(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_count_upvalues(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_forward(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_forward_method(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_library_upvalues(state: *mut ffi::lua_State, index: c_int) -> c_int;
}

pub(super) fn noop(lua: &Lua) -> Result<Function> {
    unsafe { lua.create_c_function(fxserver_noop) }
}

pub(super) fn compact_table(lua: &Lua, table: &Table) -> Result<()> {
    unsafe { lua.create_c_function(fxserver_compact_table)? }.call(table)
}

pub(super) fn finalize_tables(lua: &Lua) -> Result<()> {
    unsafe { lua.create_c_function(fxserver_finalize_tables)? }.call(())
}

pub(super) fn register(lua: &Lua, globals: &Table, strings: &Table) -> Result<()> {
    unsafe {
        let math: Table = globals.raw_get("math")?;
        lua.exec_raw::<()>(math, |state| {
            fxserver_count_upvalues(state);
            ffi::lua_settop(state, 0);
        })?;
        globals.raw_set("defer", lua.create_c_function(fxserver_defer)?)?;
        strings.raw_set("strconcat", lua.create_c_function(fxserver_strconcat)?)
    }
}

pub(super) fn library_upvalues(lua: &Lua, function: &Function) -> Result<i32> {
    let mut count = 0;
    unsafe {
        lua.exec_raw::<()>(function, |state| {
            count = fxserver_library_upvalues(state, 1);
            ffi::lua_settop(state, 0);
        })?;
    }
    Ok(count)
}

fn is_script_builtin(lua: &Lua, function: &Function) -> Result<bool> {
    let mut builtin = false;
    unsafe {
        lua.exec_raw::<()>(function, |state| {
            if ffi::lua_iscfunction(state, 1) == 0 {
                let mut info: ffi::lua_Debug = std::mem::zeroed();
                ffi::lua_getinfo(state, c">S".as_ptr(), &mut info);
                builtin = CStr::from_ptr(info.source)
                    .to_str()
                    .is_ok_and(super::builtin::is_builtin);
            }
            ffi::lua_settop(state, 0);
        })?;
    }
    Ok(builtin)
}

const GENERAL_SLOT: c_int = 3;

#[derive(Default)]
struct KeptForVm(Vec<Rc<dyn Any>>);

fn keep_for_vm(lua: &Lua, data: Rc<dyn Any>) {
    let kept = lua.app_data_mut::<KeptForVm>();
    if let Some(mut kept) = kept {
        kept.0.push(data);
        return;
    }
    lua.set_app_data(KeptForVm(vec![data]));
}

pub(super) fn with_fast_path<T: 'static>(
    lua: &Lua,
    function: &Function,
    data: &Rc<T>,
    fast: ffi::lua_CFunction,
) -> Result<Function> {
    keep_for_vm(lua, Rc::<T>::clone(data));
    let data = LightUserData(Rc::as_ptr(data).cast_mut().cast());
    unsafe {
        lua.exec_raw((function, data), |state| {
            let general = ffi::lua_tocfunction(state, 1);
            let captured = ffi::lua_getupvalue(state, 1, 1);
            let (Some(general), false) = (general, captured.is_null()) else {
                ffi::luaL_error(state, c"a fast path needs a Rust function".as_ptr());
                return;
            };
            ffi::lua_rotate(state, 2, 1);
            ffi::lua_pushcfunction(state, general);
            ffi::lua_pushcclosure(state, fast, GENERAL_SLOT);
            ffi::lua_rotate(state, 1, 1);
            ffi::lua_settop(state, 1);
        })
    }
}

pub(super) unsafe fn general(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        match ffi::lua_tocfunction(state, ffi::lua_upvalueindex(GENERAL_SLOT)) {
            Some(function) => function(state),
            None => 0,
        }
    }
}

fn wrap(lua: &Lua, function: &Function, wrapper: ffi::lua_CFunction) -> Result<Function> {
    lua.named_registry_value::<Table>("resource.traceback.wrappers")?
        .raw_set(function, "hidden")?;
    unsafe {
        lua.exec_raw(function, |state| {
            ffi::lua_pushcclosure(state, wrapper, 1);
        })
    }
}

pub(super) fn method(lua: &Lua, function: &Function) -> Result<Function> {
    wrap(lua, function, fxserver_forward_method)
}

fn compile_functions(lua: &Lua, table: &Table) -> Result<()> {
    let mut replaced = Vec::new();
    for pair in table.pairs::<Value, Value>() {
        if let (name, Value::Function(function)) = pair?
            && is_script_builtin(lua, &function)?
        {
            replaced.push((name, function));
        }
    }
    for (name, function) in replaced {
        table.raw_set(name, wrap(lua, &function, fxserver_forward)?)?;
    }
    Ok(())
}

const SHARED_PACKERS: [&str; 11] = [
    "char int8 signed_char",
    "f false",
    "int16 short",
    "int32 integer long",
    "int64 long_long signed",
    "nil null",
    "t true",
    "uint16 unsigned_short",
    "uint32 unsigned_int unsigned_long",
    "uint64 unsigned unsigned_long_long",
    "uint8 unsigned_char",
];

fn share_functions(lua: &Lua, globals: &Table) -> Result<()> {
    let debug: Table = globals.raw_get("debug")?;
    debug.raw_set("getmetatable", globals.raw_get::<Value>("getmetatable")?)?;
    let null: Function = globals.raw_get::<Table>("json")?.raw_get("null")?;
    let msgpack: Table = globals.raw_get("msgpack")?;
    lua.set_named_registry_value(super::msgpack::SENTINEL, &null)?;
    msgpack.raw_set("null", &null)?;
    msgpack.raw_set("sentinel", null)?;
    let packers: Table = msgpack.raw_get("packers")?;
    for names in SHARED_PACKERS {
        let mut names = names.split(' ');
        let shared: Value = packers.raw_get(names.next())?;
        for name in names {
            packers.raw_set(name, &shared)?;
        }
    }
    Ok(())
}

pub(super) fn install(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    share_functions(lua, &globals)?;
    for name in [
        "Citizen", "io", "os", "json", "msgpack", "string", "table", "math", "utf8",
    ] {
        if let Some(library) = globals.raw_get::<Option<Table>>(name)? {
            compile_functions(lua, &library)?;
        }
    }
    compile_functions(lua, &globals)
}
