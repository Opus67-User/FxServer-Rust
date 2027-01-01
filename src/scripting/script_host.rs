use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_int,
    rc::{Rc, Weak},
};

use mlua::{
    Error, Function, IntoLuaMulti, Lua, LuaString, Result, Table, Thread, Value, WeakLua, ffi,
    thread::ThreadStatus,
};

use super::{error_text, performance, scheduler};
use crate::profiler::functions;

pub(super) const MAX_CALL_DEPTH: usize = 256;

#[derive(Clone, Copy)]
enum Routine {
    Boundary,
    Event,
    CallReference,
    DeleteReference,
    DuplicateReference,
    StackTrace,
}

const ROUTINES: [(&str, Routine); 6] = [
    ("SetBoundaryRoutine", Routine::Boundary),
    ("SetEventRoutine", Routine::Event),
    ("SetCallRefRoutine", Routine::CallReference),
    ("SetDeleteRefRoutine", Routine::DeleteReference),
    ("SetDuplicateRefRoutine", Routine::DuplicateReference),
    ("SetStackTraceRoutine", Routine::StackTrace),
];

pub(super) struct Host {
    lua: WeakLua,
    pub(super) name: Rc<str>,
    pub(super) instance: i32,
    pub(super) generation: u64,
    active: Cell<bool>,
    routines: RefCell<[Option<Function>; ROUTINES.len()]>,
    make_reference: RefCell<Option<Function>>,
    running: Table,
    boundary: Table,
    held: RefCell<HashMap<Vec<u8>, u32>>,
}

struct Frame {
    host: Option<Rc<Host>>,
    name: Rc<str>,
    start: Option<i64>,
    end: Option<i64>,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    static HOSTS: RefCell<Vec<Weak<Host>>> = const { RefCell::new(Vec::new()) };
    static RECOVERING: Cell<bool> = const { Cell::new(false) };
}

pub(super) struct Entered(());

impl Drop for Entered {
    fn drop(&mut self) {
        let host = STACK.with_borrow(|stack| stack.last().and_then(|frame| frame.host.clone()));
        if let Some(lua) = host.and_then(|host| host.lua.try_upgrade()) {
            scheduler::flush(&lua);
        }
        let frame = STACK.with_borrow_mut(Vec::pop);
        drop(frame);
        if performance::collecting() {
            performance::leave();
        }
        if functions::selected() {
            functions::leave();
        }
        if STACK.with_borrow(Vec::is_empty) {
            RECOVERING.set(false);
        }
    }
}

fn push(host: Option<Rc<Host>>, name: Rc<str>) -> Entered {
    if performance::collecting() {
        performance::enter(&name);
    }
    if functions::selected() {
        let lua = host.as_ref().and_then(|host| host.lua.try_upgrade());
        functions::enter(lua.as_ref(), &name);
    }
    STACK.with_borrow_mut(|stack| {
        stack.push(Frame {
            host,
            name,
            start: None,
            end: None,
        });
    });
    Entered(())
}

pub(super) fn enter_name(name: &Rc<str>) -> Entered {
    push(None, Rc::clone(name))
}

pub(super) fn enter(lua: &Lua) -> Option<Entered> {
    let host = current(lua)?;
    let name = Rc::clone(&host.name);
    Some(push(Some(host), name))
}

pub(super) fn current(lua: &Lua) -> Option<Rc<Host>> {
    lua.app_data_ref::<Rc<Host>>().map(|host| Rc::clone(&host))
}

pub(super) fn is_active(name: &str) -> bool {
    STACK.with_borrow(|stack| {
        stack
            .last()
            .is_some_and(|frame| frame.name.as_ref() == name)
    })
}

pub(super) fn is_on_stack(name: &str) -> bool {
    STACK.with_borrow(|stack| stack.iter().any(|frame| frame.name.as_ref() == name))
}

pub(super) fn is_running(lua: &Lua) -> bool {
    current(lua).is_some_and(|host| {
        STACK.with_borrow(|stack| {
            stack.iter().any(|frame| {
                frame
                    .host
                    .as_ref()
                    .is_some_and(|active| Rc::ptr_eq(active, &host))
            })
        })
    })
}

pub(super) fn invoking_resource() -> Option<Rc<str>> {
    STACK.with_borrow(|stack| {
        stack
            .iter()
            .rev()
            .nth(1)
            .map(|frame| Rc::clone(&frame.name))
    })
}

pub(super) fn recovering() -> bool {
    RECOVERING.replace(true)
}

#[unsafe(no_mangle)]
extern "C" fn fxserver_submit_start(present: c_int, boundary: ffi::lua_Integer) {
    STACK.with_borrow_mut(|stack| {
        if let Some(frame) = stack.last_mut() {
            frame.start = (present != 0).then_some(boundary);
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fxserver_submit_end(boundary: ffi::lua_Integer) {
    STACK.with_borrow_mut(|stack| {
        if let Some(frame) = stack.last_mut() {
            frame.end = Some(boundary);
        }
    });
}

pub(super) fn walk_stack(mut visit: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let frames: Vec<_> = STACK.with_borrow(|stack| {
        stack
            .iter()
            .rev()
            .filter_map(|frame| Some((frame.host.clone()?, frame.start, frame.end)))
            .collect()
    });
    for (host, start, end) in frames {
        if let Some(lines) = host.walk(end, start)? {
            visit(&lines.as_bytes())?;
        }
    }
    Ok(())
}

pub(super) fn trace(lua: &Lua, text: &str) {
    let print = lua
        .globals()
        .raw_get::<Table>("Citizen")
        .and_then(|citizen| citizen.raw_get::<Function>("Trace"));
    if print.and_then(|print| print.call::<()>(text)).is_err() {
        crate::console::error!("{}", text.trim_end());
    }
}

pub(super) fn collect_references_to(resource: &str) -> Result<()> {
    let hosts = HOSTS.with_borrow(Vec::clone);
    for host in hosts.iter().filter_map(Weak::upgrade) {
        let holds = host.held.borrow().keys().any(|reference| {
            reference
                .strip_prefix(resource.as_bytes())
                .is_some_and(|rest| rest.starts_with(b":"))
        });
        if holds && let Some(lua) = host.lua() {
            lua.load("collectgarbage()").set_name("=[C]").exec()?;
        }
    }
    Ok(())
}

fn call_on_main(lua: &Lua, arguments: impl IntoLuaMulti) -> Result<Value> {
    unsafe {
        lua.exec_raw(arguments, |state| {
            ffi::lua_rawgeti(state, ffi::LUA_REGISTRYINDEX, ffi::LUA_RIDX_MAINTHREAD);
            let main = ffi::lua_tothread(state, -1);
            ffi::lua_pop(state, 1);
            let count = ffi::lua_gettop(state);
            if main == state {
                ffi::lua_call(state, count - 1, 1);
                return;
            }
            ffi::luaL_checkstack(state, 1, std::ptr::null());
            if ffi::lua_checkstack(main, count + 1) == 0 {
                ffi::lua_settop(state, 0);
                ffi::lua_pushnil(state);
                return;
            }
            ffi::lua_xmove(state, main, count);
            let status: c_int = ffi::lua_pcall(main, count - 1, 1, 0);
            ffi::lua_xmove(main, state, 1);
            if status != ffi::LUA_OK {
                ffi::lua_error(state);
            }
        })
    }
}

impl Host {
    fn routine(&self, routine: Routine) -> Option<Function> {
        self.routines.borrow()[routine as usize].clone()
    }

    fn entered(self: &Rc<Self>) -> Result<Option<(Lua, Entered)>> {
        let Some(lua) = self.lua.try_upgrade().filter(|_| self.active.get()) else {
            return Ok(None);
        };
        if STACK.with_borrow(Vec::len) >= MAX_CALL_DEPTH {
            return Err(Error::runtime("function reference nesting limit exceeded"));
        }
        let entered = push(Some(Rc::clone(self)), Rc::clone(&self.name));
        Ok(Some((lua, entered)))
    }

    fn failed(&self, lua: &Lua, action: &str, error: &Error) {
        trace(
            lua,
            &format!(
                "Error running {action} for resource {}: {}\n",
                self.name,
                error_text(error)
            ),
        );
    }

    pub(super) fn lua(&self) -> Option<Lua> {
        self.lua.try_upgrade().filter(|_| self.active.get())
    }

    pub(super) fn identity(&self, id: i32) -> String {
        format!("{}:{}:{id}", self.name, self.instance)
    }

    pub(super) fn boundary(&self) -> &Table {
        &self.boundary
    }

    pub(super) fn running(&self) -> &Table {
        &self.running
    }

    pub(super) fn event(self: &Rc<Self>, name: &[u8], payload: &[u8], source: &str) -> Result<()> {
        let Some(routine) = self.routine(Routine::Event) else {
            return Ok(());
        };
        let Some((lua, _entered)) = self.entered()? else {
            return Ok(());
        };
        let result = unsafe {
            lua.exec_raw::<()>(routine, |state| {
                for text in [name, payload, source.as_bytes()] {
                    ffi::lua_pushlstring(state, text.as_ptr().cast(), text.len());
                }
                ffi::lua_call(state, 3, 0);
            })
        };
        if let Err(error) = result {
            self.failed(&lua, "system event handling function", &error);
        }
        Ok(())
    }

    pub(super) fn call_reference(
        self: &Rc<Self>,
        id: i32,
        payload: &[u8],
    ) -> Result<Option<LuaString>> {
        let Some(routine) = self.routine(Routine::CallReference) else {
            return Ok(None);
        };
        let Some((lua, _entered)) = self.entered()? else {
            return Ok(None);
        };
        let result = unsafe {
            lua.exec_raw::<Option<LuaString>>(routine, |state| {
                ffi::lua_pushinteger(state, id.into());
                ffi::lua_pushlstring(state, payload.as_ptr().cast(), payload.len());
                ffi::lua_call(state, 2, 1);
            })
        };
        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                self.failed(&lua, "call reference function", &error);
                Ok(None)
            }
        }
    }

    pub(super) fn duplicate_reference(self: &Rc<Self>, id: i32) -> Result<i32> {
        let Some(routine) = self.routine(Routine::DuplicateReference) else {
            return Ok(-1);
        };
        let Some((lua, _entered)) = self.entered()? else {
            return Ok(-1);
        };
        Ok(routine.call(id).unwrap_or_else(|error| {
            self.failed(&lua, "system ref duplication function", &error);
            -1
        }))
    }

    pub(super) fn delete_reference(self: &Rc<Self>, id: i32) -> Result<()> {
        let Some(routine) = self.routine(Routine::DeleteReference) else {
            return Ok(());
        };
        let Some((lua, _entered)) = self.entered()? else {
            return Ok(());
        };
        if let Err(error) = routine.call::<()>(id) {
            self.failed(&lua, "system ref deletion function", &error);
        }
        Ok(())
    }

    pub(super) fn reference(&self, callback: &Value) -> Result<Option<LuaString>> {
        let make = self.make_reference.borrow().clone();
        make.map_or(Ok(None), |make| make.call(callback))
    }

    fn walk(&self, start: Option<i64>, end: Option<i64>) -> Result<Option<LuaString>> {
        let Some(routine) = self.routine(Routine::StackTrace) else {
            return Ok(None);
        };
        let Some(lua) = self.lua.try_upgrade() else {
            return Ok(None);
        };
        let count = self.running.raw_get::<Option<i64>>(0)?.unwrap_or(0);
        let thread = self
            .running
            .raw_get::<Option<Thread>>(count)?
            .filter(|thread| thread.status() != ThreadStatus::Error);
        match call_on_main(&lua, (routine, start, thread, end, Value::Nil)) {
            Ok(Value::String(lines)) => Ok(Some(lines)),
            Ok(_) => Ok(None),
            Err(error) => {
                self.failed(&lua, "stack trace function", &error);
                Ok(None)
            }
        }
    }

    pub(super) fn hold(&self, reference: &[u8]) {
        *self
            .held
            .borrow_mut()
            .entry(reference.to_vec())
            .or_default() += 1;
    }

    pub(super) fn let_go(&self, reference: &[u8]) {
        let mut held = self.held.borrow_mut();
        if let Some(copies) = held.get_mut(reference) {
            *copies -= 1;
            if *copies == 0 {
                held.remove(reference);
            }
        }
    }

    pub(super) fn close(&self) -> Vec<(Vec<u8>, u32)> {
        self.active.set(false);
        self.held.take().into_iter().collect()
    }
}

pub(super) fn register(lua: &Lua, name: &str, instance: i32, generation: u64) -> Result<Rc<Host>> {
    let host = Rc::new(Host {
        lua: lua.weak(),
        name: Rc::from(name),
        instance,
        generation,
        active: Cell::new(true),
        routines: RefCell::default(),
        make_reference: RefCell::default(),
        running: lua.create_table()?,
        boundary: lua.create_table()?,
        held: RefCell::default(),
    });
    lua.set_app_data(Rc::clone(&host));
    let channel = format!("script:{name}:warning");
    let warning = RefCell::new(String::new());
    lua.set_warning_function(move |_, text, more| {
        warning.borrow_mut().push_str(text);
        if !more {
            let text = warning.take();
            crate::console::line(
                &channel,
                format_args!("Warning: {}", text.trim_end_matches('\n')),
                true,
            );
        }
        Ok(())
    });
    HOSTS.with_borrow_mut(|hosts| {
        hosts.retain(|host| host.strong_count() > 0);
        hosts.push(Rc::downgrade(&host));
    });
    let citizen: Table = lua.globals().raw_get("Citizen")?;
    for (name, routine) in ROUTINES {
        citizen.raw_set(
            name,
            lua.create_function(move |lua, callback: Value| {
                if let Some(host) = current(lua)
                    && let Value::Function(callback) = callback
                {
                    if matches!(routine, Routine::Boundary) && host.boundary.is_empty() {
                        host.boundary.raw_set(1, &callback)?;
                    }
                    host.routines.borrow_mut()[routine as usize].get_or_insert(callback);
                }
                Ok(())
            })?,
        )?;
    }
    citizen.raw_set("SetTickRoutine", super::native_functions::noop(lua)?)?;
    for (name, start) in [("SubmitBoundaryStart", true), ("SubmitBoundaryEnd", false)] {
        citizen.raw_set(name, super::stock_functions::submit(lua, start)?)?;
    }
    Ok(host)
}

pub(super) fn finish_loading(lua: &Lua) -> Result<()> {
    let citizen: Table = lua.globals().raw_get("Citizen")?;
    if let Some(host) = current(lua) {
        *host.make_reference.borrow_mut() = Some(citizen.raw_get("GetFunctionReference")?);
    }
    Ok(())
}
