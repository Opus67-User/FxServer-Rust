use std::{collections::HashMap, ffi::c_void};

use mlua::{Error, Lua, LuaString, Result, Table, Thread, Value};

use super::{MAX_BUFFER_BYTES, charge_instruction_budget};

const FIRST: usize = 10;
const LAST: usize = 11;
const SCHEDULER: &str = "citizen:/scripting/lua/scheduler.lua";

enum Frame {
    Script { level: usize, caller: usize },
    Native(LuaString),
    Wrap,
    Boundary,
}

fn frames(lua: &Lua) -> Result<Vec<Frame>> {
    let wrappers: Table = lua.named_registry_value("resource.traceback.wrappers")?;
    let mut frames = Vec::new();
    for level in 0.. {
        let Some(function) = lua.inspect_stack(level, |frame| frame.function()) else {
            break;
        };
        charge_instruction_budget(lua, 1 + (level / 32) as u32)?;
        match wrappers.raw_get::<Option<LuaString>>(function)? {
            Some(tag) if tag == "hidden" => continue,
            Some(tag) if tag == "handler" => {
                if let Some(Frame::Script { caller, .. }) = frames.last_mut() {
                    *caller = level;
                }
            }
            Some(tag) => frames.push(Frame::Native(tag)),
            None => frames.push(Frame::Script {
                level,
                caller: level,
            }),
        }
    }
    let thread = lua.current_thread();
    let coroutines: Option<Table> = lua.named_registry_value(super::scheduler::COROUTINES)?;
    let own_coroutine = coroutines
        .map(|threads| threads.raw_get::<Option<bool>>(&thread))
        .transpose()?
        .flatten()
        .is_some();
    if !own_coroutine && thread != lua.named_registry_value::<Thread>("resource.traceback.main")? {
        frames.extend([Frame::Wrap, Frame::Boundary]);
    }
    Ok(frames)
}

type Names = HashMap<*const c_void, Option<LuaString>>;

fn global_names(lua: &Lua, stack: &[Frame]) -> Result<Names> {
    let mut names = Names::new();
    for frame in stack
        .iter()
        .take(FIRST + 1)
        .chain(stack.iter().rev().take(LAST))
    {
        if let Frame::Script { level, .. } = frame
            && let Some(id) = lua.inspect_stack(*level, |frame| frame.function().to_pointer())
        {
            names.insert(id, None);
        }
    }
    if !names.is_empty() {
        lua.globals().for_each(|key: Value, value: Value| {
            charge_instruction_budget(lua, 1)?;
            if let (Value::String(key), Value::Function(function)) = (key, value)
                && let Some(name) = names.get_mut(&function.to_pointer())
            {
                name.get_or_insert(key);
            }
            Ok(())
        })?;
    }
    Ok(names)
}

fn describe(lua: &Lua, frame: &Frame, entry: bool, globals: &Names) -> String {
    let (level, caller) = match frame {
        Frame::Wrap => return format!("{SCHEDULER}:67: in local 'wrap'"),
        Frame::Boundary => {
            return format!("{SCHEDULER}:71: in function <{SCHEDULER}:55>\n\t(...tail calls...)");
        }
        Frame::Native(name) => return format!("[C]: in function '{}'", name.to_string_lossy()),
        Frame::Script { level, caller } => (*level, *caller),
    };
    lua.inspect_stack(level, |frame| {
        let source = frame.source();
        let file = source.short_src.as_deref().unwrap_or("?");
        let mut line = match frame.current_line() {
            Some(n) if n > 0 => format!("{file}:{n}: in "),
            _ => format!("{file}: in "),
        };
        let name = lua
            .inspect_stack(caller, |parent| {
                let names = parent.names();
                let kind = match names.name_what? {
                    "global" => "function",
                    kind => kind,
                };
                Some(format!("{kind} '{}'", names.name?))
            })
            .flatten();
        if let Some(Some(name)) = globals.get(&frame.function().to_pointer()) {
            line.push_str(&format!("function '{}'", name.to_string_lossy()));
        } else if entry && !frame.is_tail_call() {
            line.push_str("upvalue 'fn'");
        } else if let Some(name) = name {
            line.push_str(&name);
        } else {
            match source.what {
                "main" => line.push_str("main chunk"),
                "C" => line.push('?'),
                _ => line.push_str(&format!(
                    "function <{file}:{}>",
                    source.line_defined.unwrap_or(0)
                )),
            }
        }
        if frame.is_tail_call() {
            line.push_str("\n\t(...tail calls...)");
        }
        line
    })
    .expect("active Lua traceback frame")
}

fn other_thread(lua: &Lua, thread: Thread, message: Value, level: Value) -> Result<Value> {
    if !message.is_nil() && lua.coerce_string(message.clone())?.is_none() {
        return Ok(message);
    }
    let level = lua.coerce_integer(level)?.unwrap_or(0);
    // SAFETY: Lua keeps the arguments on this stack, and exec_raw catches Lua errors.
    unsafe {
        lua.exec_raw((thread, message, level), |state| {
            let thread = mlua::ffi::lua_tothread(state, 1);
            let message = mlua::ffi::lua_tostring(state, 2);
            let level = mlua::ffi::lua_tointeger(state, 3) as _;
            mlua::ffi::luaL_traceback(state, thread, message, level);
            mlua::ffi::lua_replace(state, 1);
            mlua::ffi::lua_settop(state, 1);
        })
    }
}

pub(super) fn format(lua: &Lua, (first, second, third): (Value, Value, Value)) -> Result<Value> {
    let (message, level) = match first {
        Value::Thread(thread) if thread != lua.current_thread() => {
            return other_thread(lua, thread, second, third);
        }
        Value::Thread(_) => (second, third),
        message => (message, second),
    };
    let mut bytes = Vec::new();
    if !message.is_nil() {
        let Some(text) = lua.coerce_string(message.clone())? else {
            return Ok(message);
        };
        bytes.extend_from_slice(&text.as_bytes());
        bytes.push(b'\n');
    }
    let start = if level.is_nil() {
        1
    } else {
        let Some(n) = lua.coerce_integer(level.clone())? else {
            let reason = if lua.coerce_number(level.clone())?.is_some() {
                "number has no integer representation".to_string()
            } else {
                format!("number expected, got {}", level.type_name())
            };
            return Err(Error::runtime(format!(
                "bad argument #2 to 'debug.traceback' ({reason})"
            )));
        };
        n as usize
    };
    bytes.extend_from_slice(b"stack traceback:");
    let stack = frames(lua)?;
    let stack = stack.get(start..).unwrap_or_default();
    let globals = global_names(lua, stack)?;
    let mut index = 0;
    while index < stack.len() {
        bytes.extend_from_slice(b"\n\t");
        if index == FIRST && stack.len() > FIRST + LAST + 1 {
            let skipped = stack.len() - FIRST - LAST - 1;
            bytes.extend_from_slice(format!("...\t(skipping {skipped} levels)").as_bytes());
            index += skipped + 1;
        } else {
            let entry = matches!(stack.get(index + 1), Some(Frame::Wrap));
            let line = describe(lua, &stack[index], entry, &globals);
            if bytes.len() + line.len() > MAX_BUFFER_BYTES {
                return Err(Error::runtime("stack trace exceeds the Lua memory limit"));
            }
            bytes.extend_from_slice(line.as_bytes());
            index += 1;
        }
    }
    Ok(Value::String(lua.create_string(bytes)?))
}
