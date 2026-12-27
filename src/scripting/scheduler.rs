use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{
    Error, Function, Lua, MultiValue, StdLib, Table, Thread, UserData, Value, WeakLua,
    thread::ThreadStatus,
};

const DETACHED: &str = "scheduler.detached";

#[derive(Default)]
struct Pending {
    #[cfg(test)]
    merge: bool,
    registration: std::rc::Weak<super::tick_queue::Registration>,
    batching: bool,
    last_sequence: i64,
    boundary: Option<Function>,
    entries: HashMap<i64, Scheduled>,
    deadlines: BTreeSet<(Instant, i64, i64)>,
    next_tick: VecDeque<(Instant, i64, i64)>,
    canceled: usize,
    detached: HashMap<usize, Scheduled>,
}

type Resume = Box<dyn Fn(&Thread, MultiValue) -> mlua::Result<MultiValue>>;
type Completion = Box<dyn FnOnce(mlua::Result<MultiValue>)>;

struct Scheduled {
    id: i64,
    sequence: i64,
    deadline: Option<Instant>,
    thread: Thread,
    start: Option<Function>,
    resume: Option<Resume>,
    complete: Option<Completion>,
}

#[derive(Clone, Default)]
pub(super) struct Awaited(Rc<RefCell<Option<WaitingThread>>>);

struct WaitingThread {
    owner: WeakLua,
    id: i64,
}

impl UserData for Awaited {}

struct AwaitSentinel;

impl UserData for AwaitSentinel {}

impl Awaited {
    pub(super) fn wake(&self) {
        let Some(WaitingThread { owner, id }) = self.0.borrow_mut().take() else {
            return;
        };
        let Some(lua) = owner.try_upgrade() else {
            return;
        };
        let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
        let entry = pending.borrow_mut().remove(id);
        if let Some(entry) = entry
            && let Err(error) = resume(&lua, entry, Instant::now())
        {
            crate::console::error!(
                "Lua thread failed after a function reference completed: {error:#}"
            );
        }
    }
}

impl Pending {
    fn deadline(&self) -> Option<Instant> {
        self.deadlines
            .first()
            .into_iter()
            .chain(self.next_tick.front())
            .min()
            .map(|&(time, ..)| time)
    }

    fn publish(&self) {
        if !self.batching
            && let Some(registration) = self.registration.upgrade()
        {
            registration.schedule(self.deadline());
        }
    }

    fn reserve_id(&mut self) -> mlua::Result<i64> {
        let sequence = self
            .last_sequence
            .checked_add(1)
            .ok_or_else(|| Error::runtime("scheduler ID limit reached"))?;
        self.last_sequence = sequence;
        Ok(sequence)
    }

    fn enqueue(&mut self, mut entry: Scheduled, immediate: bool) -> mlua::Result<i64> {
        let sequence = self.reserve_id()?;
        entry.sequence = sequence;
        if entry.id == 0 {
            entry.id = sequence;
        }
        if let Some(deadline) = entry.deadline {
            let key = (deadline, sequence, entry.id);
            if immediate && self.next_tick.back().is_none_or(|last| *last < key) {
                self.next_tick.push_back(key);
            } else {
                self.deadlines.insert(key);
            }
        }
        let id = entry.id;
        self.entries.insert(id, entry);
        self.publish();
        Ok(id)
    }

    fn remove(&mut self, id: i64) -> Option<Scheduled> {
        let entry = self.entries.remove(&id)?;
        if let Some(deadline) = entry.deadline {
            let key = (deadline, entry.sequence, id);
            if self.next_tick.front() == Some(&key) {
                self.next_tick.pop_front();
            } else if !self.deadlines.remove(&key) {
                let index = self.next_tick.binary_search(&key).expect("queued wakeup");
                self.next_tick[index].2 = 0;
                self.canceled += 1;
                if self.canceled >= 64 && self.canceled * 2 >= self.next_tick.len() {
                    self.next_tick.retain(|entry| entry.2 != 0);
                    self.canceled = 0;
                }
            }
            while self.canceled != 0 && self.next_tick.front().is_some_and(|entry| entry.2 == 0) {
                self.next_tick.pop_front();
                self.canceled -= 1;
            }
        }
        self.publish();
        Some(entry)
    }

    fn due(&self, now: Instant) -> Vec<(i64, i64)> {
        #[cfg(test)]
        if self.merge {
            return self.merged_due(now);
        }
        let mut due: Vec<_> = self
            .next_tick
            .iter()
            .take_while(|(deadline, ..)| *deadline <= now)
            .filter(|entry| entry.2 != 0)
            .map(|&(_, sequence, id)| (sequence, id))
            .collect();
        if self
            .deadlines
            .first()
            .is_some_and(|&(time, ..)| time <= now)
        {
            due.extend(
                self.deadlines
                    .iter()
                    .take_while(|(deadline, ..)| *deadline <= now)
                    .map(|&(_, sequence, id)| (sequence, id)),
            );
            due.sort_unstable();
        }
        due
    }

    #[cfg(test)]
    fn merged_due(&self, now: Instant) -> Vec<(i64, i64)> {
        let mut expired: Vec<_> = self
            .deadlines
            .iter()
            .take_while(|(deadline, ..)| *deadline <= now)
            .map(|&(_, sequence, id)| (sequence, id))
            .collect();
        expired.sort_unstable();
        let mut ready = Vec::with_capacity(self.next_tick.len() + expired.len());
        let mut timers = expired.into_iter().peekable();
        for &(_, sequence, id) in self
            .next_tick
            .iter()
            .take_while(|(deadline, ..)| *deadline <= now)
        {
            if id != 0 {
                while let Some(timer) = timers.next_if(|timer| timer.0 < sequence) {
                    ready.push(timer);
                }
                ready.push((sequence, id));
            }
        }
        ready.extend(timers);
        ready
    }
}

impl Scheduled {
    fn new(thread: Thread, deadline: Option<Instant>) -> Self {
        Self {
            id: 0,
            sequence: 0,
            deadline,
            thread,
            start: None,
            resume: None,
            complete: None,
        }
    }

    fn begin(lua: &Lua, callback: Function, deadline: Option<Instant>) -> mlua::Result<Self> {
        let (thread, id) = boundary_thread(lua)?;
        let mut entry = Self::new(thread, deadline);
        entry.id = id;
        entry.start = Some(callback);
        Ok(entry)
    }

    fn resume(&mut self, values: MultiValue) -> mlua::Result<MultiValue> {
        if let Some(callback) = self.start.take() {
            return self
                .thread
                .resume((callback, self.id))
                .map_err(|error| without_runtime_frames(&error));
        }
        match &self.resume {
            Some(resume) => resume(&self.thread, values),
            None => self
                .thread
                .resume(values)
                .map_err(|error| without_runtime_frames(&error)),
        }
    }

    fn cancel(self) {
        if let Some(complete) = self.complete {
            complete(Err(Error::runtime("Lua thread was canceled")));
        }
    }

    fn finish(self, result: mlua::Result<MultiValue>) -> mlua::Result<()> {
        if let Some(complete) = self.complete {
            complete(result);
            Ok(())
        } else {
            result.map(|_| ())
        }
    }
}

fn delay_ms(delay: f64) -> i32 {
    delay.trunc() as i32
}

fn wake_time(now: Instant, delay: i64) -> Option<Instant> {
    now.checked_add(Duration::from_millis(delay.max(0) as u64))
}

fn resume_deadline(now: Instant, value: Option<&Value>) -> mlua::Result<Option<Instant>> {
    let delay = match value {
        Some(Value::Integer(delay)) => *delay,
        Some(Value::Number(delay)) => *delay as i64,
        Some(Value::Nil) => 0,
        _ => return Ok(None),
    };
    wake_time(now, delay)
        .map(Some)
        .ok_or_else(|| Error::runtime("scheduler deadline is out of range"))
}

pub(super) fn without_runtime_frames(error: &Error) -> Error {
    let mut cause = error;
    while let Error::CallbackError { cause: inner, .. } = cause {
        cause = inner;
    }
    let Error::RuntimeError(message) = cause else {
        return error.clone();
    };
    let mut hidden = false;
    let lines: Vec<_> = message
        .lines()
        .filter(|line| {
            hidden = line.starts_with("\tcitizen:/scripting/lua/")
                || hidden && *line == "\t(...tail calls...)";
            !hidden
        })
        .collect();
    Error::runtime(lines.join("\n"))
}

pub(super) fn boundary_thread(lua: &Lua) -> mlua::Result<(Thread, i64)> {
    let (boundary, id) = {
        let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
        let mut pending = pending.borrow_mut();
        let id = pending.reserve_id()?;
        (pending.boundary.clone().expect("thread boundary"), id)
    };
    Ok((lua.create_thread(boundary)?, id))
}

fn enqueue(lua: &Lua, entry: Scheduled, immediate: bool) -> mlua::Result<i64> {
    lua.app_data_ref::<RefCell<Pending>>()
        .expect("scheduler")
        .borrow_mut()
        .enqueue(entry, immediate)
}

fn schedule(lua: &Lua, callback: Function, delay: i32) -> mlua::Result<i64> {
    let deadline = wake_time(Instant::now(), i64::from(delay))
        .ok_or_else(|| Error::runtime("scheduler deadline is out of range"))?;
    enqueue(lua, Scheduled::begin(lua, callback, Some(deadline))?, false)
}

fn attach_waiter(
    lua: &Lua,
    entry: &mut Scheduled,
    pending: &Awaited,
    woken: &Rc<Cell<bool>>,
) -> mlua::Result<MultiValue> {
    let (pending, woken) = (pending.clone(), Rc::clone(woken));
    let wake = lua.create_function(move |_, _: MultiValue| {
        woken.set(true);
        pending.wake();
        Ok(())
    })?;
    entry.resume(MultiValue::from_iter([Value::Function(wake)]))
}

fn defer(lua: &Lua, mut entry: Scheduled, value: Option<&Value>, now: Instant) -> mlua::Result<()> {
    if let Some(Value::UserData(sentinel)) = value
        && sentinel.is::<AwaitSentinel>()
    {
        let (pending, woken) = (Awaited::default(), Rc::new(Cell::new(false)));
        let result = attach_waiter(lua, &mut entry, &pending, &woken);
        let values = match result {
            Ok(values) if entry.thread.status() == ThreadStatus::Resumable => values,
            result => return entry.finish(result),
        };
        if values.back().is_some_and(|value| !value.is_nil()) {
            return defer(lua, entry, values.back(), now);
        }
        entry.deadline = woken.get().then_some(now);
        let id = enqueue(lua, entry, false)?;
        if !woken.get() {
            *pending.0.borrow_mut() = Some(WaitingThread {
                owner: lua.weak(),
                id,
            });
        }
        return Ok(());
    }
    if let Some(Value::UserData(value)) = value
        && let Ok(awaited) = value.borrow::<Awaited>()
    {
        let mut waiter = awaited.0.borrow_mut();
        if waiter.is_some() {
            drop(waiter);
            return entry.finish(Err(Error::runtime(
                "function reference already has a waiting thread",
            )));
        }
        entry.deadline = None;
        let id = enqueue(lua, entry, false)?;
        *waiter = Some(WaitingThread {
            owner: lua.weak(),
            id,
        });
    } else {
        match resume_deadline(now, value) {
            Ok(None) => return detach(lua, entry),
            Ok(deadline) => entry.deadline = deadline,
            Err(error) => return entry.finish(Err(error)),
        }
        let immediate = entry.deadline == Some(now);
        enqueue(lua, entry, immediate)?;
    }
    Ok(())
}

fn detach(lua: &Lua, entry: Scheduled) -> mlua::Result<()> {
    if entry.complete.is_none() {
        return Ok(());
    }
    lua.named_registry_value::<Table>(DETACHED)?
        .raw_set(&entry.thread, true)?;
    lua.app_data_ref::<RefCell<Pending>>()
        .expect("scheduler")
        .borrow_mut()
        .detached
        .insert(entry.thread.to_pointer() as usize, entry);
    Ok(())
}

pub(super) fn schedule_resume(
    lua: &Lua,
    thread: Thread,
    first_values: MultiValue,
    on_resume: impl Fn(&Thread, MultiValue) -> mlua::Result<MultiValue> + 'static,
    on_done: impl FnOnce(mlua::Result<MultiValue>) + 'static,
) -> mlua::Result<()> {
    let mut entry = Scheduled::new(thread, None);
    entry.resume = Some(Box::new(on_resume));
    entry.complete = Some(Box::new(on_done));
    defer(lua, entry, first_values.back(), Instant::now())
}

pub(super) fn run_immediate(lua: &Lua, callback: Function) -> mlua::Result<()> {
    start_immediate(lua, callback).map(|_| ())
}

fn start_immediate(lua: &Lua, callback: Function) -> mlua::Result<bool> {
    let mut entry = Scheduled::begin(lua, callback, None)?;
    let values = entry.resume(MultiValue::new())?;
    if entry.thread.status() == ThreadStatus::Resumable {
        defer(lua, entry, values.back(), Instant::now())?;
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(RefCell::new(Pending::default()));
    lua.load_std_libs(StdLib::COROUTINE)?;
    let globals = lua.globals();
    let coroutine: Table = globals.raw_get("coroutine")?;
    let detached = lua.create_table()?;
    lua.set_named_registry_value(DETACHED, &detached)?;
    let finish = lua.create_function(
        |lua, (thread, succeeded, values): (Thread, bool, MultiValue)| {
            let entry = lua
                .app_data_ref::<RefCell<Pending>>()
                .expect("scheduler")
                .borrow_mut()
                .detached
                .remove(&(thread.to_pointer() as usize));
            let Some(entry) = entry else {
                return Ok(());
            };
            entry.finish(if succeeded {
                Ok(values)
            } else {
                let message = match values.front() {
                    Some(value) => value.to_string()?,
                    None => "nil".to_owned(),
                };
                Err(Error::runtime(message))
            })
        },
    )?;
    crate::scripting::builtin::COROUTINE
        .load(lua)?
        .call::<()>((
            &coroutine,
            detached,
            finish,
            lua.create_function(super::error_value)?,
            lua.create_function(super::stock_functions::resume)?,
        ))?;
    let boundary: Function = crate::scripting::builtin::BOUNDARY
        .load(lua)?
        .call(super::stock_functions::noop(lua)?)?;
    lua.app_data_ref::<RefCell<Pending>>()
        .expect("scheduler")
        .borrow_mut()
        .boundary = Some(boundary);
    let wait = super::stock_functions::wait(lua)?;
    let create_thread =
        lua.create_function(|lua, function: Function| schedule(lua, function, 0))?;
    let set_timeout = lua.create_function(|lua, (delay, function): (f64, Function)| {
        schedule(lua, function, delay_ms(delay))
    })?;
    let clear_timeout = lua.create_function(|lua, id: i64| {
        let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
        let removed = pending.borrow_mut().remove(i64::from(id as i32));
        if let Some(entry) = removed {
            entry.cancel();
            return Ok(true);
        }
        Ok(false)
    })?;
    let citizen: Table = globals.raw_get("Citizen")?;
    citizen.raw_set(
        "CreateThreadNow",
        lua.create_function(
            |lua, function: Function| match start_immediate(lua, function) {
                Ok(yielded) => Ok(yielded),
                Err(error) => {
                    crate::console::error!("Lua thread failed during startup: {error:#}");
                    Ok(false)
                }
            },
        )?,
    )?;
    for (name, function) in [
        ("Wait", wait),
        ("CreateThread", create_thread),
        ("SetTimeout", set_timeout),
        ("ClearTimeout", clear_timeout),
    ] {
        citizen.raw_set(name, &function)?;
        globals.raw_set(name, function)?;
    }
    Ok(())
}

pub(super) fn register_await(lua: &Lua) -> mlua::Result<()> {
    let raise: Function = lua.globals().raw_get("error")?;
    crate::scripting::builtin::AWAIT
        .load(lua)?
        .call((lua.create_userdata(AwaitSentinel)?, raise))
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
    if let Some(pending) = lua.app_data_ref::<RefCell<Pending>>() {
        let mut entries: Vec<_> = {
            let mut pending = pending.borrow_mut();
            pending.deadlines.clear();
            pending.next_tick.clear();
            pending.canceled = 0;
            pending.publish();
            let entries = std::mem::take(&mut pending.entries).into_values();
            entries
                .chain(std::mem::take(&mut pending.detached).into_values())
                .collect()
        };
        entries.sort_unstable_by_key(|entry| entry.sequence);
        for entry in entries {
            entry.cancel();
        }
    }
}

pub(super) fn tick(lua: &Lua, resource: &str, now: Instant) -> bool {
    let Some(pending) = lua.app_data_ref::<RefCell<Pending>>() else {
        return false;
    };
    let due = pending.borrow().due(now);
    if due.is_empty() {
        return false;
    }
    let nested = std::mem::replace(&mut pending.borrow_mut().batching, true);
    for (_, id) in due {
        let entry = pending.borrow_mut().remove(id);
        if let Some(entry) = entry
            && let Err(error) = resume(lua, entry, now)
        {
            crate::console::line(
                &format!("script:{resource}"),
                format_args!("resource {resource:?} Lua thread failed: {error:#}"),
                true,
            );
        }
    }
    let mut pending = pending.borrow_mut();
    pending.batching = nested;
    pending.publish();
    true
}

fn resume(lua: &Lua, mut entry: Scheduled, now: Instant) -> mlua::Result<()> {
    if entry.thread.status() != ThreadStatus::Resumable {
        return Ok(());
    }
    match entry.resume(MultiValue::new()) {
        Ok(values) if entry.thread.status() == ThreadStatus::Resumable => {
            defer(lua, entry, values.back(), Instant::now().max(now))
        }
        result => entry.finish(result),
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;

    #[test]
    fn compacts_canceled_immediate_wakeups_without_reordering_survivors() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
ids = {}
done = {}
for i = 1, 257 do
    ids[i] = CreateThread(function()
        Wait(0)
        done[#done+1] = i
    end)
end
"#,
        )
        .exec()?;
        tick(&lua, "probe", Instant::now());
        lua.load("for i=256,2,-1 do if i%4~=1 then assert(ClearTimeout(ids[i])) end end")
            .exec()?;
        tick(&lua, "probe", Instant::now());
        lua.load("assert(#done==65) for i=1,65 do assert(done[i]==4*i-3) end")
            .exec()?;
        assert!(next_deadline(&lua).is_none());
        let pending = lua.app_data_ref::<RefCell<Pending>>().unwrap();
        assert_eq!(pending.borrow().canceled, 0);
        assert!(pending.borrow().next_tick.is_empty());
        Ok(())
    }

    #[test]
    fn cancels_timers_and_resumes_threads_after_yield() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
steps = {}
local id = SetTimeout(0, function() error("canceled timeout ran") end)
assert(ClearTimeout(id + 0x100000000))
assert(not ClearTimeout(id))
Citizen.CreateThread(function()
    steps[#steps + 1] = 'before wait'
    assert(select('#', Wait()) == 0)
    steps[#steps + 1] = 'after wait'
end)
Citizen.SetTimeout(0, function() steps[#steps + 1] = 'timeout' end)
"#,
        )
        .exec()?;
        let pending = lua.app_data_ref::<RefCell<Pending>>().unwrap();
        let last_deadline = pending
            .borrow()
            .entries
            .values()
            .filter_map(|entry| entry.deadline)
            .max()
            .unwrap();
        tick(&lua, "probe", last_deadline);
        assert_eq!(
            lua.globals().get::<Vec<String>>("steps")?,
            ["before wait", "timeout"]
        );
        tick(&lua, "probe", next_deadline(&lua).unwrap());
        assert_eq!(
            lua.globals().get::<Vec<String>>("steps")?,
            ["before wait", "timeout", "after wait"]
        );
        assert!(next_deadline(&lua).is_none());
        Ok(())
    }

    #[test]
    fn cancels_yielded_and_due_tasks_only_by_their_original_ids() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
local sleeper = CreateThread(function() Wait(20000) end)
local victim
SetTimeout(0, function()
    assert(ClearTimeout(victim))
    assert(not ClearTimeout(victim))
    assert(not ClearTimeout(victim + 1))
    assert(ClearTimeout(sleeper))
    done = true
end)
victim = SetTimeout(0, function() ran = true end)
"#,
        )
        .exec()?;
        tick(&lua, "probe", Instant::now());
        assert!(lua.globals().get::<bool>("done")?);
        assert!(!lua.globals().get::<bool>("ran")?);
        assert!(next_deadline(&lua).is_none());
        let pending = lua.app_data_ref::<RefCell<Pending>>().unwrap();
        assert!(pending.borrow().deadlines.is_empty());
        assert!(pending.borrow().entries.is_empty());
        Ok(())
    }

    #[test]
    fn interleaves_repeated_wakes_with_delayed_and_cancelled_tasks() -> Result<()> {
        for merge in [false, true] {
            let lua = super::super::new_vm()?;
            lua.globals().set("Citizen", lua.create_table()?)?;
            register(&lua)?;
            lua.app_data_ref::<RefCell<Pending>>()
                .unwrap()
                .borrow_mut()
                .merge = merge;
            lua.load(
                r#"
steps = {}
local cancel
CreateThread(function()
    Wait(0)
    steps[#steps + 1] = 'first'
    assert(ClearTimeout(cancel))
    Wait(0)
    steps[#steps + 1] = 'last'
end)
CreateThread(function()
    Wait(20)
    steps[#steps + 1] = 'delayed'
end)
CreateThread(function()
    Wait(0)
    steps[#steps + 1] = 'second'
end)
cancel = CreateThread(function()
    Wait(0)
    steps[#steps + 1] = 'cancelled'
end)
"#,
            )
            .exec()?;
            let now = Instant::now() + Duration::from_secs(5);
            tick(&lua, "probe", now);
            assert_eq!(next_deadline(&lua), Some(now));
            tick(&lua, "probe", now + Duration::from_millis(25));
            assert_eq!(
                lua.globals().get::<Vec<String>>("steps")?,
                ["first", "delayed", "second"]
            );
            tick(&lua, "probe", now + Duration::from_secs(1));
            assert_eq!(
                lua.globals().get::<Vec<String>>("steps")?,
                ["first", "delayed", "second", "last"]
            );
            assert!(next_deadline(&lua).is_none());
        }
        Ok(())
    }

    #[test]
    fn scripts_resume_their_own_threads_and_run_long_loops() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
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
            tick(&lua, "probe", Instant::now() + Duration::from_secs(1));
        }
        assert_eq!(lua.globals().get::<String>("answer")?, "answer7");
        assert!(lua.globals().get::<bool>("finished")?);
        assert!(lua.globals().get::<Option<bool>>("resumed")?.is_none());
        assert!(next_deadline(&lua).is_none());
        Ok(())
    }

    #[test]
    fn runs_due_bookmarks_in_registration_order_and_defers_nested_tasks() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
steps = {}
SetTimeout(40, function()
    steps[#steps + 1] = 'first timeout'
    SetTimeout(0, function() steps[#steps + 1] = 'nested timeout' end)
end)
CreateThread(function()
    steps[#steps + 1] = 'second thread'
    Wait(0)
    steps[#steps + 1] = 'second resumed'
end)
"#,
        )
        .exec()?;
        let now = Instant::now() + Duration::from_secs(1);
        tick(&lua, "probe", now);
        assert_eq!(
            lua.globals().get::<Vec<String>>("steps")?,
            ["first timeout", "second thread"]
        );
        tick(&lua, "probe", now + Duration::from_secs(1));
        assert_eq!(
            lua.globals().get::<Vec<String>>("steps")?,
            [
                "first timeout",
                "second thread",
                "nested timeout",
                "second resumed"
            ]
        );
        Ok(())
    }

    #[test]
    fn completes_adopted_coroutines_and_cancels_pending_callbacks() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        let body: Function = lua
            .load("return function() Wait(0); return 42 end")
            .eval()?;
        let completed = std::rc::Rc::new(RefCell::new(Vec::new()));
        for cancel in [false, true] {
            let task = lua.create_thread(body.clone())?;
            let first = task.resume(())?;
            let results = std::rc::Rc::clone(&completed);
            schedule_resume(
                &lua,
                task,
                first,
                |thread, values| thread.resume(values),
                move |result| results.borrow_mut().push(result),
            )?;
            if cancel {
                cancel_all(&lua);
            } else {
                tick(&lua, "probe", next_deadline(&lua).unwrap());
            }
        }
        let completed = completed.borrow();
        let [finished, canceled] = completed.as_slice() else {
            panic!("expected exactly two completions");
        };
        assert_eq!(
            finished.as_ref().unwrap().front(),
            Some(&Value::Integer(42))
        );
        assert!(canceled.is_err());
        assert!(next_deadline(&lua).is_none());
        Ok(())
    }
}
