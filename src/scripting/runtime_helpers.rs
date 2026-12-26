use mlua::{Error, Lua, MultiValue, Result, Table, Value};

use super::scheduler::Awaited;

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

fn get_info(lua: &Lua, (level, options): (i64, Option<String>)) -> Result<Option<Table>> {
    if !(0..=i32::MAX as i64).contains(&level) {
        return Ok(None);
    }
    let options = options.as_deref().unwrap_or("Slnut");
    if !options.bytes().all(|byte| b"Slnut".contains(&byte)) {
        return Err(Error::runtime(
            "bad argument #2 to 'getinfo' (invalid option)",
        ));
    }
    let info = lua.create_table()?;
    lua.inspect_stack(level as usize, |frame| -> Result<_> {
        if options.contains('S') {
            let source = frame.source();
            info.raw_set("source", source.source.as_deref())?;
            info.raw_set("short_src", source.short_src.as_deref())?;
            info.raw_set("what", source.what)?;
            info.raw_set("linedefined", source.line_defined.map_or(-1, |n| n as i64))?;
            info.raw_set(
                "lastlinedefined",
                source.last_line_defined.map_or(-1, |n| n as i64),
            )?;
        }
        if options.contains('l') {
            info.raw_set(
                "currentline",
                frame.current_line().map_or(-1, |line| line as i64),
            )?;
        }
        if options.contains('n') {
            let names = frame.names();
            info.raw_set("name", names.name.as_deref())?;
            info.raw_set("namewhat", names.name_what.unwrap_or(""))?;
        }
        if options.contains('u') {
            let stack = frame.stack();
            info.raw_set("nparams", stack.num_params)?;
            info.raw_set("nups", stack.num_upvalues)?;
            info.raw_set("isvararg", stack.is_vararg)?;
        }
        if options.contains('t') {
            info.raw_set("istailcall", frame.is_tail_call())?;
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
    globals
        .raw_get::<Table>("debug")?
        .raw_set("getinfo", lua.create_function(get_info)?)?;
    let create = lua.create_function(|lua, (array, hash): (usize, usize)| {
        if array > super::MAX_LUA_MEMORY / 8 || hash > super::MAX_LUA_MEMORY / 8 {
            return Err(Error::runtime("table capacity exceeds Lua memory limit"));
        }
        lua.create_table_with_capacity(array, hash)
    })?;
    super::builtin::COLLECTIONS.load(lua)?.call::<()>(create)?;
    let waiter = lua.create_function(|lua, ()| {
        let pending = Awaited::default();
        let token = lua.create_userdata(pending.clone())?;
        let wake = lua.create_function(move |_, ()| {
            pending.wake();
            Ok(())
        })?;
        Ok((token, wake))
    })?;
    super::builtin::PROMISE.load(lua)?.call::<()>(waiter)?;
    super::library::register(lua)
}
