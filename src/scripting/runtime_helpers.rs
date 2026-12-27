use std::ffi::{CStr, c_int};

use mlua::{Error, Function, Lua, MultiValue, Result, Table, Thread, Value, ffi};

fn joaat(_: &Lua, args: MultiValue) -> Result<i64> {
    match args.front() {
        Some(Value::String(text)) => Ok(crate::hash::rage_hash(
            text.as_bytes().iter().map(u8::to_ascii_lowercase),
        ) as i32 as i64),
        Some(Value::Integer(number)) => Ok(*number),
        Some(Value::Number(number))
            if number.fract() == 0.0
                && *number >= i64::MIN as f64
                && *number < -(i64::MIN as f64) =>
        {
            Ok(*number as i64)
        }
        Some(Value::Number(_)) => Ok(0),
        Some(Value::Boolean(flag)) => Ok(i64::from(*flag)),
        value => Err(Error::runtime(format!(
            "bad argument #1 to 'joaat' (string expected, got {})",
            value.map_or("no value", Value::type_name)
        ))),
    }
}

fn active_lines(lua: &Lua, function: &Function) -> Result<Value> {
    unsafe {
        lua.exec_raw(function, |state| {
            let mut info: ffi::lua_Debug = std::mem::zeroed();
            ffi::lua_getinfo(state, c">L".as_ptr(), &mut info);
        })
    }
}

fn describe(lua: &Lua, info: &Table, function: &Function, options: &str) -> Result<bool> {
    let details = function.info();
    let builtin = details
        .source
        .as_deref()
        .is_some_and(super::builtin::is_builtin);
    let native = builtin || details.what == "C";
    if options.contains('S') {
        let line = |line: Option<usize>| line.filter(|_| !native).map_or(-1, |n| n as i64);
        info.raw_set("linedefined", line(details.line_defined))?;
        info.raw_set("lastlinedefined", line(details.last_line_defined))?;
        if native {
            info.raw_set("source", "=[C]")?;
            info.raw_set("short_src", "[C]")?;
            info.raw_set("what", "C")?;
        } else {
            info.raw_set("source", details.source)?;
            info.raw_set("short_src", details.short_src)?;
            info.raw_set("what", details.what)?;
        }
    }
    if options.contains('u') {
        info.raw_set("nparams", if native { 0 } else { details.num_params })?;
        let library = super::native_functions::library_upvalues(lua, function)?;
        info.raw_set(
            "nups",
            if native {
                library as u8
            } else {
                details.num_upvalues
            },
        )?;
        info.raw_set("isvararg", native || details.is_vararg)?;
    }
    if options.contains('L') && !native {
        info.raw_set("activelines", active_lines(lua, function)?)?;
    }
    if options.contains('r') {
        info.raw_set("ftransfer", 0)?;
        info.raw_set("ntransfer", 0)?;
    }
    Ok(native)
}

fn is_public(lua: &Lua, function: &Function) -> Result<bool> {
    for entry in lua.globals().pairs::<Value, Value>() {
        match entry?.1 {
            Value::Function(global) if global == *function => return Ok(true),
            Value::Table(library) if library != lua.globals() => {
                for entry in library.pairs::<Value, Value>() {
                    if matches!(entry?.1, Value::Function(member) if member == *function) {
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

fn thread_info(lua: &Lua, thread: &Thread, level: i64, options: &str) -> Result<Option<Table>> {
    let Ok(level) = c_int::try_from(level) else {
        return Ok(None);
    };
    let mut line = -1;
    let mut tail_call = false;
    let mut name = None;
    let mut name_what = String::new();
    let function: Option<Function> = unsafe {
        lua.exec_raw(thread, |state| {
            let thread = ffi::lua_tothread(state, 1);
            let mut frame: ffi::lua_Debug = std::mem::zeroed();
            if level < 0
                || ffi::lua_getstack(thread, level, &mut frame) == 0
                || ffi::lua_checkstack(thread, 1) == 0
            {
                ffi::lua_settop(state, 0);
                ffi::lua_pushnil(state);
                return;
            }
            ffi::lua_getinfo(thread, c"fnlt".as_ptr(), &mut frame);
            ffi::lua_xmove(thread, state, 1);
            line = frame.currentline;
            tail_call = frame.istailcall != 0;
            let text = |pointer| CStr::from_ptr(pointer).to_string_lossy().into_owned();
            name = (!frame.name.is_null()).then(|| text(frame.name));
            name_what = text(frame.namewhat);
            ffi::lua_replace(state, 1);
        })?
    };
    let Some(function) = function else {
        return Ok(None);
    };
    let info = lua.create_table()?;
    let native = describe(lua, &info, &function, options)?;
    if options.contains('l') {
        info.raw_set("currentline", if native { -1 } else { line })?;
    }
    if options.contains('n') {
        info.raw_set("name", name)?;
        info.raw_set("namewhat", name_what)?;
    }
    if options.contains('t') {
        info.raw_set("istailcall", tail_call)?;
    }
    if options.contains('f') && (!native || is_public(lua, &function)?) {
        info.raw_set("func", function)?;
    }
    Ok(Some(info))
}

fn get_info(lua: &Lua, name: &str, mut args: MultiValue) -> Result<Option<Table>> {
    let thread = match args.front() {
        Some(Value::Thread(thread)) => Some(thread.clone()),
        _ => None,
    };
    if thread.is_some() {
        args.pop_front();
    }
    let options = match args.get(1) {
        None | Some(Value::Nil) => "Slnrutf".to_owned(),
        Some(_) => super::library::string(lua, name, 2, &args)?.to_string_lossy(),
    };
    if !options.bytes().all(|byte| b"SlnrutLf".contains(&byte)) {
        let detail = if options.starts_with('>') {
            "invalid option '>'"
        } else {
            "invalid option"
        };
        return Err(super::library::detail_error(lua, name, 2, detail));
    }
    if let Some(Value::Function(function)) = args.front() {
        let info = lua.create_table()?;
        describe(lua, &info, function, &options)?;
        if options.contains('l') {
            info.raw_set("currentline", -1)?;
        }
        if options.contains('n') {
            info.raw_set("namewhat", "")?;
        }
        if options.contains('t') {
            info.raw_set("istailcall", false)?;
        }
        if options.contains('f') {
            info.raw_set("func", function)?;
        }
        return Ok(Some(info));
    }
    let level = super::library::integer(lua, name, 1, &args)?;
    if let Some(thread) = thread.filter(|thread| *thread != lua.current_thread()) {
        return thread_info(lua, &thread, level, &options);
    }
    if !(0..=i32::MAX as i64).contains(&level) {
        return Ok(None);
    }
    let Some(visible) = super::traceback::visible_frame(lua, level as usize)? else {
        return Ok(None);
    };
    let wrapped = visible
        .wrapper
        .map(|tag| {
            lua.named_registry_value::<Table>("resource.traceback.wrappers")?
                .raw_get::<Function>(tag)
        })
        .transpose()?;
    let info = lua.create_table()?;
    lua.inspect_stack(visible.level, |frame| -> Result<_> {
        let function = wrapped.clone().unwrap_or_else(|| frame.function());
        let native = describe(lua, &info, &function, &options)?;
        if options.contains('l') {
            let line = frame.current_line().filter(|_| !native);
            info.raw_set("currentline", line.map_or(-1, |line| line as i64))?;
        }
        if options.contains('n') {
            let names = |frame: &mlua::debug::Debug| -> Result<()> {
                let names = frame.names();
                info.raw_set("name", names.name.as_deref())?;
                info.raw_set("namewhat", names.name_what.unwrap_or(""))
            };
            if wrapped
                .as_ref()
                .is_some_and(|function| *function != frame.function())
            {
                lua.inspect_stack(visible.level + 1, names).transpose()?;
            } else {
                names(frame)?;
            }
        }
        if options.contains('t') {
            info.raw_set("istailcall", frame.is_tail_call())?;
        }
        if options.contains('f') && (!native || wrapped.is_some() || is_public(lua, &function)?) {
            info.raw_set("func", function)?;
        }
        Ok(info)
    })
    .transpose()
}

fn register_resource_tools(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let resource_files: Option<Table> = globals.raw_get("os")?;
    lua.load_std_libs(mlua::StdLib::OS)?;
    let library = globals.raw_get::<Table>("os")?;
    let time = resource_files.map_or_else(|| lua.create_table(), Ok)?;
    for name in ["time", "date", "difftime", "clock"] {
        time.raw_set(name, library.raw_get::<mlua::Function>(name)?)?;
    }
    time.raw_set(
        "getenv",
        lua.create_function(|_, name: String| {
            Ok((cfg!(windows) && name == "OS").then_some("Windows_NT"))
        })?,
    )?;
    globals.raw_set("os", time)
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    register_resource_tools(lua)?;
    let globals = lua.globals();
    globals.raw_set("joaat", lua.create_function(joaat)?)?;
    let debug: Table = globals.raw_get("debug")?;
    super::library::add(lua, &debug, "getinfo", get_info)?;
    let general = debug.raw_get::<Function>("getinfo")?;
    lua.named_registry_value::<Table>("resource.traceback.wrappers")?
        .raw_set(&general, "hidden")?;
    debug.raw_set("getinfo", super::stock_functions::get_info(lua, general)?)?;
    let create = lua.create_function(|lua, (array, hash): (usize, usize)| {
        if array > super::MAX_LUA_MEMORY / 8 || hash > super::MAX_LUA_MEMORY / 8 {
            return Err(Error::runtime("table capacity exceeds Lua memory limit"));
        }
        lua.create_table_with_capacity(array, hash)
    })?;
    super::builtin::COLLECTIONS.load(lua)?.call::<()>(create)?;
    super::library::register(lua)
}
