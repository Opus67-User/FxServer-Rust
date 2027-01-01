use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    ffi::{c_int, c_void},
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{
    Error, Function, LightUserData, Lua, MultiValue, StdLib, Table, Thread, Value, ffi,
    thread::ThreadStatus,
};

use super::{
    library,
    script_host::{self, Host},
    stock_functions,
};

unsafe extern "C-unwind" {
    fn fxserver_reattach(state: *mut ffi::lua_State) -> c_int;
}

static AWAIT_SENTINEL: u8 = 0;

#[derive(Clone)]
struct Bookmark {
    thread: Thread,
    boundary: i64,
}

type Scheduled = (Instant, i64, i64, Bookmark);

#[derive(Default)]
struct Pending {
    registration: std::rc::Weak<super::tick_queue::Registration>,
    batching: bool,
    earliest: Option<Instant>,
    last_id: i64,
    last_sequence: i64,
    soon: Vec<(i64, i32, Bookmark)>,
    deadlines: BTreeMap<(Instant, i64), (i64, Bookmark)>,
    next_tick: VecDeque<Scheduled>,
}

struct Threads {
    run: Function,
    create_now: Function,
}

impl Pending {
    fn deadline(&self) -> Option<Instant> {
        let timer = self.deadlines.first_key_value().map(|(key, _)| key.0);
        let next = self.next_tick.front().map(|entry| entry.0);
        timer.into_iter().chain(next).min()
    }

    fn publish(&self) {
        if !self.batching
            && let Some(registration) = self.registration.upgrade()
        {
            registration.schedule(self.deadline());
        }
    }

    fn reserve_id(&mut self) -> i64 {
        self.last_id = if self.last_id >= i64::from(i32::MAX) {
            1
        } else {
            self.last_id + 1
        };
        self.last_id
    }

    fn schedule(&mut self, id: i64, bookmark: Bookmark, delay: i64) {
        let now = Instant::now();
        let now = self.earliest.map_or(now, |earliest| earliest.max(now));
        let Some(deadline) = now.checked_add(Duration::from_millis(delay.max(0) as u64)) else {
            return;
        };
        self.last_sequence += 1;
        let sequence = self.last_sequence;
        if delay <= 0 && self.next_tick.back().is_none_or(|last| last.0 <= deadline) {
            self.next_tick.push_back((deadline, sequence, id, bookmark));
        } else {
            self.deadlines.insert((deadline, sequence), (id, bookmark));
        }
        self.publish();
    }

    fn take_due(&mut self, now: Instant) -> Vec<Scheduled> {
        let count = self.next_tick.iter().take_while(|e| e.0 <= now).count();
        let mut due: Vec<_> = self.next_tick.drain(..count).collect();
        if self
            .deadlines
            .first_key_value()
            .is_some_and(|(key, _)| key.0 <= now)
        {
            while let Some(entry) = self.deadlines.first_entry()
                && entry.key().0 <= now
            {
                let ((deadline, sequence), (id, bookmark)) = entry.remove_entry();
                due.push((deadline, sequence, id, bookmark));
            }
            due.sort_unstable_by_key(|entry| entry.1);
        }
        due
    }
}

fn with_pending<T>(lua: &Lua, action: impl FnOnce(&mut Pending) -> T) -> T {
    let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
    action(&mut pending.borrow_mut())
}

pub(super) fn flush(lua: &Lua) {
    let Some(pending) = lua.app_data_ref::<RefCell<Pending>>() else {
        return;
    };
    let mut pending = pending.borrow_mut();
    if pending.soon.is_empty() {
        return;
    }
    for (id, timeout, bookmark) in std::mem::take(&mut pending.soon) {
        pending.schedule(id, bookmark, i64::from(timeout));
    }
}

fn resume_with(lua: &Lua, thread: &Thread, argument: Function) -> mlua::Result<()> {
    unsafe {
        lua.exec_raw((thread, argument), |state| {
            let thread = ffi::lua_tothread(state, 1);
            let mut results = 0;
            ffi::luaL_checkstack(thread, 1, std::ptr::null());
            ffi::lua_xmove(state, thread, 1);
            crate::profiler::functions::fxserver_profile_routine(thread);
            let status = ffi::lua_resume(thread, state, 1, &mut results);
            if status <= ffi::LUA_YIELD {
                ffi::lua_pop(thread, results);
            }
            ffi::lua_settop(state, 0);
        })
    }
}

fn close(lua: &Lua, thread: &Thread) -> mlua::Result<(c_int, Value)> {
    let mut status = ffi::LUA_OK;
    let value = unsafe {
        lua.exec_raw(thread, |state| {
            let thread = ffi::lua_tothread(state, 1);
            status = ffi::lua_closethread(thread, state);
            if status == ffi::LUA_OK {
                ffi::lua_pushnil(state);
            } else {
                ffi::lua_xmove(thread, state, 1);
            }
            ffi::lua_replace(state, 1);
        })
    }?;
    Ok((status, value))
}

fn message(value: &Value) -> String {
    let text = match value {
        Value::String(text) => Some(text.to_string_lossy()),
        Value::Error(error) => Some(super::error_text(error)),
        Value::Table(table) => table
            .metatable()
            .and_then(|meta| meta.raw_get::<Option<Function>>("__tostring").ok()?)
            .and_then(|convert| convert.call::<Value>(table).ok())
            .and_then(|text| Some(text.as_string()?.to_string_lossy())),
        _ => None,
    };
    text.unwrap_or_else(|| "error object is not a string".to_owned())
}

fn report(lua: &Lua, thread: &Thread, status: c_int, error: &Value) {
    let error = message(error);
    script_host::trace(lua, &format!("^1SCRIPT ERROR: {error}^7\n"));
    match super::natives::stack_trace::current() {
        Ok(lines) => script_host::trace(lua, &lines),
        Err(failure) => crate::console::error!("could not read the script stack: {failure}"),
    }
    let (closed, closing) = close(lua, thread).unwrap_or((status, Value::Nil));
    if closed != status || message(&closing) != error {
        script_host::trace(
            lua,
            &format!(
                "^1Error while closing to-be-closed variables: {}^7\n",
                message(&closing)
            ),
        );
    }
}

fn is_await(value: &Value) -> bool {
    matches!(value, Value::LightUserData(LightUserData(pointer))
        if std::ptr::eq(*pointer, sentinel().0))
}

fn sentinel() -> LightUserData {
    LightUserData((&raw const AWAIT_SENTINEL).cast_mut().cast::<c_void>())
}

fn reattach(lua: &Lua, bookmark: &Bookmark) -> mlua::Result<Function> {
    let run = lua.create_function(|lua, (thread, boundary): (Thread, i64)| {
        run(lua, Bookmark { thread, boundary })
    })?;
    unsafe {
        lua.exec_raw((run, &bookmark.thread, bookmark.boundary), |state| {
            ffi::lua_pushcclosure(state, fxserver_reattach, 3);
        })
    }
}

fn wait_again(lua: &Lua, bookmark: Bookmark, value: Value) {
    let delay = match value {
        Value::Nil => 0,
        Value::Integer(delay) => delay,
        Value::Number(delay) => delay as i64,
        value if is_await(&value) => {
            let resumed =
                reattach(lua, &bookmark).and_then(|wake| resume_with(lua, &bookmark.thread, wake));
            if let Err(error) = resumed {
                crate::console::error!("could not resume an awaiting thread: {error}");
            }
            return;
        }
        _ => return,
    };
    with_pending(lua, |pending| {
        let id = pending.reserve_id();
        pending.schedule(id, bookmark, delay);
    });
}

fn suspended(
    lua: &Lua,
    (thread, boundary, status, results, value): (Thread, i64, c_int, c_int, Value),
) -> mlua::Result<bool> {
    if status != ffi::LUA_YIELD {
        report(lua, &thread, status, &value);
        return Ok(false);
    }
    if results > 0 {
        let bookmark = Bookmark {
            thread: thread.clone(),
            boundary,
        };
        wait_again(lua, bookmark, value);
    }
    Ok(thread.status() == ThreadStatus::Resumable)
}

fn run(lua: &Lua, bookmark: Bookmark) -> mlua::Result<()> {
    if bookmark.thread.status() != ThreadStatus::Resumable {
        return Ok(());
    }
    let run = {
        let threads = lua.app_data_ref::<Threads>();
        threads.expect("scheduler threads").run.clone()
    };
    let delay: Value = run.call((&bookmark.thread, bookmark.boundary))?;
    if matches!(delay, Value::Integer(_) | Value::Number(_)) {
        wait_again(lua, bookmark, delay);
    }
    Ok(())
}

fn create(lua: &Lua, host: &Host, callback: Value) -> mlua::Result<(i64, Bookmark)> {
    let boundary = host.boundary().raw_get::<Option<Function>>(1)?;
    let boundary = boundary.ok_or_else(|| Error::runtime("the script scheduler is not loaded"))?;
    let (boundary, start) = boundary.call::<(i64, Function)>(callback)?;
    let thread = lua.create_thread(start)?;
    let id = with_pending(lua, Pending::reserve_id);
    Ok((id, Bookmark { thread, boundary }))
}

fn active_host(lua: &Lua) -> mlua::Result<Rc<Host>> {
    script_host::current(lua).ok_or_else(|| Error::runtime("the script host is not ready"))
}

fn create_later(lua: &Lua, callback: Value, timeout: i32) -> mlua::Result<i64> {
    let host = active_host(lua)?;
    let (id, bookmark) = create(lua, &host, callback)?;
    let entered = script_host::is_running(lua);
    with_pending(lua, |pending| {
        if entered {
            pending.soon.push((id, timeout, bookmark));
        } else {
            pending.schedule(id, bookmark, i64::from(timeout));
        }
    });
    Ok(id)
}

pub(super) fn run_immediate(lua: &Lua, callback: Value) -> mlua::Result<bool> {
    let create = {
        let threads = lua.app_data_ref::<Threads>();
        threads.expect("scheduler threads").create_now.clone()
    };
    create.call(callback)
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(RefCell::new(Pending::default()));
    lua.load_std_libs(StdLib::COROUTINE)?;
    let globals = lua.globals();
    let coroutine: Table = globals.raw_get("coroutine")?;
    super::builtin::COROUTINE.load(lua)?.call::<()>((
        &coroutine,
        lua.create_function(super::error_value)?,
        lua.create_function(stock_functions::resume)?,
    ))?;
    let citizen: Table = globals.raw_get("Citizen")?;
    citizen.raw_set("Wait", stock_functions::wait(lua)?)?;
    citizen.raw_set(
        "AwaitSentinel",
        lua.create_function(|_, ()| Ok(sentinel()))?,
    )?;
    let first = |arguments: &MultiValue| arguments.front().cloned().unwrap_or(Value::Nil);
    library::add(lua, &citizen, "CreateThread", move |lua, _, arguments| {
        create_later(lua, first(&arguments), 0)
    })?;
    let host = active_host(lua)?;
    let suspended = lua.create_function(suspended)?;
    let threads = Threads {
        run: stock_functions::run_thread(lua, host.running(), &suspended)?,
        create_now: stock_functions::create_thread_now(
            lua,
            host.running(),
            &suspended,
            host.boundary(),
        )?,
    };
    citizen.raw_set("CreateThreadNow", &threads.create_now)?;
    lua.set_app_data(threads);
    library::add(lua, &citizen, "SetTimeout", |lua, name, arguments| {
        let timeout = library::number(lua, name, 1, &arguments)?.trunc() as i32;
        create_later(
            lua,
            arguments.get(1).cloned().unwrap_or(Value::Nil),
            timeout,
        )
    })?;
    library::add(lua, &citizen, "ClearTimeout", |lua, name, arguments| {
        let id = i64::from(library::integer(lua, name, 1, &arguments)? as i32);
        Ok(with_pending(lua, |pending| {
            let position = pending.soon.iter().position(|entry| entry.0 == id);
            position.map(|index| pending.soon.remove(index)).is_some()
        }))
    })
}

pub(super) fn attach(lua: &Lua, registration: Rc<super::tick_queue::Registration>) {
    if let Some(pending) = lua.app_data_ref::<RefCell<Pending>>() {
        let mut pending = pending.borrow_mut();
        pending.registration = Rc::downgrade(&registration);
        pending.publish();
    }
}

pub(super) fn next_deadline(lua: &Lua) -> Option<Instant> {
    lua.app_data_ref::<RefCell<Pending>>()?.borrow().deadline()
}

pub(super) fn cancel_all(lua: &Lua) {
    if lua.app_data_ref::<RefCell<Pending>>().is_none() {
        return;
    }
    let dropped = with_pending(lua, |pending| {
        let dropped = (
            std::mem::take(&mut pending.soon),
            std::mem::take(&mut pending.deadlines),
            std::mem::take(&mut pending.next_tick),
        );
        pending.publish();
        dropped
    });
    drop(dropped);
}

pub(super) fn tick(lua: &Lua, now: Instant) -> bool {
    if next_deadline(lua).is_none_or(|deadline| deadline > now) {
        return false;
    }
    let Some(host) = script_host::current(lua) else {
        return false;
    };
    let (due, nested) = with_pending(lua, |pending| {
        pending.earliest = Some(now);
        (
            pending.take_due(now),
            std::mem::replace(&mut pending.batching, true),
        )
    });
    let entered = script_host::enter(lua);
    for (_, _, _, bookmark) in due {
        if host.lua().is_none() {
            break;
        }
        if let Err(error) = run(lua, bookmark) {
            crate::console::error!("could not run a script thread: {error}");
        }
    }
    drop(entered);
    with_pending(lua, |pending| {
        pending.batching = nested;
        pending.earliest = None;
        pending.publish();
    });
    true
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;
    use crate::scripting::test_vm;

    fn steps(lua: &Lua) -> mlua::Result<Vec<String>> {
        lua.globals().get("steps")
    }

    #[test]
    fn clears_only_timers_from_the_same_call_as_stock() -> Result<()> {
        let lua = test_vm()?;
        let entered = script_host::enter(&lua);
        lua.load(
            r#"
steps = {}
local id = SetTimeout(0, function() error("cleared timeout ran") end)
assert(ClearTimeout(id + 0x100000000))
assert(not ClearTimeout(id))
late = SetTimeout(0, function() steps[#steps + 1] = 'late' end)
"#,
        )
        .exec()?;
        drop(entered);
        lua.load("assert(not ClearTimeout(late))").exec()?;
        tick(&lua, next_deadline(&lua).unwrap());
        assert_eq!(steps(&lua)?, ["late"]);
        assert!(next_deadline(&lua).is_none());
        Ok(())
    }

    #[test]
    fn runs_due_bookmarks_in_registration_order_and_defers_nested_tasks() -> Result<()> {
        let lua = test_vm()?;
        lua.load(
            r#"
steps = {}
SetTimeout(40, function()
    steps[#steps + 1] = 'first timeout'
    SetTimeout(0, function() steps[#steps + 1] = 'nested timeout' end)
end)
CreateThread(function()
    steps[#steps + 1] = 'second thread'
    assert(select('#', Wait()) == 0)
    steps[#steps + 1] = 'second resumed'
end)
CreateThread(function()
    Wait(20)
    steps[#steps + 1] = 'delayed'
end)
"#,
        )
        .exec()?;
        let now = Instant::now() + Duration::from_secs(1);
        tick(&lua, now);
        assert_eq!(steps(&lua)?, ["first timeout", "second thread"]);
        assert_eq!(next_deadline(&lua), Some(now));
        tick(&lua, now + Duration::from_secs(1));
        assert_eq!(
            steps(&lua)?,
            [
                "first timeout",
                "second thread",
                "second resumed",
                "delayed",
                "nested timeout"
            ]
        );
        Ok(())
    }

    #[test]
    fn scripts_resume_their_own_threads_and_run_long_loops() -> Result<()> {
        let lua = test_vm()?;
        lua.load(
            r#"
CreateThread(function()
    local thread = coroutine.running()
    SetTimeout(0, function() assert(coroutine.resume(thread, 'answer', 7)) end)
    local text, number = coroutine.yield()
    answer = text .. number
end)
CreateThread(function() coroutine.yield('not a delay') resumed = true end)
CreateThread(function() for _ = 1, 2000000 do end finished = true end)
local ok, message = coroutine.resume(coroutine.create(function() Citizen.Wait(0) error('bad', 0) end))
assert(ok and message == 0)
"#,
        )
        .exec()?;
        for _ in 0..3 {
            tick(&lua, Instant::now() + Duration::from_secs(1));
        }
        assert_eq!(lua.globals().get::<String>("answer")?, "answer7");
        assert!(lua.globals().get::<bool>("finished")?);
        assert!(lua.globals().get::<Option<bool>>("resumed")?.is_none());
        assert!(next_deadline(&lua).is_none());
        Ok(())
    }

    #[test]
    fn unresolved_promises_do_not_keep_threads_alive() -> Result<()> {
        let lua = test_vm()?;
        lua.load(
            r#"
collected = 0
for _ = 1, 100 do
    Citizen.CreateThreadNow(function()
        local marker <const> = setmetatable({}, {__gc = function() collected = collected + 1 end})
        Citizen.Await(promise.new())
        return marker
    end)
end
"#,
        )
        .exec()?;
        lua.load("collectgarbage() collectgarbage()").exec()?;
        assert!(lua.globals().get::<i64>("collected")? > 90);
        Ok(())
    }
}
