use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

use mlua::{Error, Function, Lua, MultiValue, StdLib, Table, Thread, Value, thread::ThreadStatus};

use super::{InstructionBudget, MAX_INSTRUCTIONS, instruction_hook, instruction_triggers};

const TICK: Duration = Duration::from_millis(15);

#[derive(Default)]
struct Pending {
    next_id: i64,
    by_deadline: BTreeMap<(Instant, i64), Thread>,
}

fn delay_ms(delay: f64) -> i32 {
    delay.trunc() as i32
}

fn wake_time(now: Instant, delay: i64) -> Option<Instant> {
    now.checked_add(Duration::from_millis(delay.max(0) as u64).max(TICK))
}

fn schedule(lua: &Lua, callback: Function, delay: i32) -> mlua::Result<i64> {
    let deadline = wake_time(Instant::now(), i64::from(delay))
        .ok_or_else(|| Error::runtime("scheduler deadline is out of range"))?;
    let task = lua.create_thread(callback)?;
    task.set_hook(instruction_triggers(), instruction_hook)?;
    let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
    let mut pending = pending.borrow_mut();
    let id = pending
        .next_id
        .checked_add(1)
        .ok_or_else(|| Error::runtime("scheduler ID limit reached"))?;
    pending.next_id = id;
    pending.by_deadline.insert((deadline, id), task);
    Ok(id)
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(RefCell::new(Pending::default()));
    lua.load_std_libs(StdLib::COROUTINE)?;
    let globals = lua.globals();
    let coroutine: Table = globals.raw_get("coroutine")?;
    globals.raw_set("coroutine", Value::Nil)?;
    let yield_fn: Function = coroutine.raw_get("yield")?;
    let wait: Function = lua
        .load(
            r#"
local yield = ...
return function(milliseconds)
    yield(milliseconds)
end
"#,
        )
        .set_name("Citizen.Wait")
        .call(yield_fn)?;
    let create_thread =
        lua.create_function(|lua, function: Function| schedule(lua, function, 0))?;
    let set_timeout = lua.create_function(|lua, (delay, function): (f64, Function)| {
        schedule(lua, function, delay_ms(delay))
    })?;
    let clear_timeout = lua.create_function(|lua, id: i64| {
        let pending = lua.app_data_ref::<RefCell<Pending>>().expect("scheduler");
        let mut pending = pending.borrow_mut();
        let key = pending
            .by_deadline
            .keys()
            .find(|(_, candidate)| *candidate == id)
            .copied();
        Ok(key.is_some_and(|key| pending.by_deadline.remove(&key).is_some()))
    })?;
    let citizen: Table = globals.raw_get("Citizen")?;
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

pub(super) fn next_deadline(lua: &Lua) -> Option<Instant> {
    let pending = lua.app_data_ref::<RefCell<Pending>>()?;
    let pending = pending.borrow();
    pending
        .by_deadline
        .first_key_value()
        .map(|(&(deadline, _), _)| deadline)
}

pub(super) fn tick(lua: &Lua, resource: &str, now: Instant) {
    let Some(pending) = lua.app_data_ref::<RefCell<Pending>>() else {
        return;
    };
    let Some(budget) = lua.app_data_ref::<InstructionBudget>() else {
        return;
    };
    budget.0.set(MAX_INSTRUCTIONS);
    while budget.0.get() != 0 {
        let Some(((_, id), task)) = ({
            let mut queue = pending.borrow_mut();
            match queue.by_deadline.first_key_value() {
                Some((&(deadline, _), _)) if deadline <= now => queue.by_deadline.pop_first(),
                _ => None,
            }
        }) else {
            break;
        };
        match task.resume::<MultiValue>(()) {
            Ok(values) if task.status() == ThreadStatus::Resumable => {
                let delay = match values.front() {
                    Some(Value::Integer(delay)) => *delay,
                    Some(Value::Number(delay)) => *delay as i64,
                    Some(Value::Nil) | None => 0,
                    _ => continue,
                };
                if let Some(deadline) = wake_time(Instant::now().max(now), delay) {
                    pending
                        .borrow_mut()
                        .by_deadline
                        .insert((deadline, id), task);
                }
            }
            Ok(_) => {}
            Err(error) => eprintln!("resource {resource:?} Lua thread failed: {error:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;

    #[test]
    fn cancels_timers_and_resumes_threads_after_yield() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
assert(coroutine == nil)
steps = {}
local id = SetTimeout(0, function() error("canceled timeout ran") end)
assert(ClearTimeout(id))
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
        let (&(last_deadline, _), _) = pending.borrow().by_deadline.last_key_value().unwrap();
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
    fn bounds_lua_instruction_use_in_scheduled_coroutines() -> Result<()> {
        let lua = super::super::new_vm()?;
        lua.globals().set("Citizen", lua.create_table()?)?;
        register(&lua)?;
        lua.load(
            r#"
SetTimeout(0, function() while true do end end)
SetTimeout(0, function() continued = true end)
"#,
        )
        .exec()?;
        let first = next_deadline(&lua).unwrap();
        tick(&lua, "probe", first);
        assert!(
            !lua.globals()
                .get::<Option<bool>>("continued")?
                .unwrap_or(false)
        );
        tick(&lua, "probe", next_deadline(&lua).unwrap());
        assert!(lua.globals().get::<bool>("continued")?);
        Ok(())
    }
}
