use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, VecDeque},
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, bail};
use mlua::{Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, required_string, string_argument},
    references::{References, RetainedReference, callable},
};

pub(super) const HASH: i64 = 0x285b_43ca;

pub(in crate::scripting) enum BuildState {
    Ready,
    Pending,
}

#[derive(Default)]
pub(in crate::scripting) struct BuildTasks {
    factories: RefCell<BTreeMap<Vec<u8>, Rc<Factory>>>,
    jobs: RefCell<HashMap<String, Job>>,
}

struct Factory {
    owner: Rc<str>,
    references: Weak<References>,
    callback: RetainedReference,
}

struct BuildStep {
    factory: Rc<Factory>,
    callback: Option<RetainedReference>,
}

#[derive(Default)]
struct Job {
    steps: VecDeque<BuildStep>,
    pending: Option<PendingStep>,
}

type Completion = Rc<RefCell<Option<std::result::Result<(), String>>>>;

struct PendingStep {
    owner: Rc<str>,
    done: Completion,
}

impl BuildTasks {
    pub(in crate::scripting) fn poll(&self, target: &str) -> Result<BuildState> {
        let current = {
            let mut jobs = self.jobs.borrow_mut();
            if let Some(pending) = jobs.get(target).and_then(|job| job.pending.as_ref())
                && pending.done.borrow().is_none()
            {
                return Ok(BuildState::Pending);
            }
            jobs.remove(target)
        };
        let mut job = match current {
            Some(job) => job,
            None => self.prepare(target),
        };
        loop {
            if let Some(pending) = job.pending.take() {
                let result = pending.done.borrow_mut().take();
                match result {
                    Some(Ok(())) => {}
                    Some(Err(error)) => {
                        bail!("Building resource {target} failed. Error data: {error}")
                    }
                    None => {
                        job.pending = Some(pending);
                        self.jobs.borrow_mut().insert(target.to_owned(), job);
                        return Ok(BuildState::Pending);
                    }
                }
            }
            let Some(step) = job.steps.pop_front() else {
                return Ok(BuildState::Ready);
            };
            job.pending = Some(step.start(target)?);
        }
    }

    fn prepare(&self, target: &str) -> Job {
        let factories: Vec<_> = self.factories.borrow().values().cloned().collect();
        let steps = factories
            .into_iter()
            .filter_map(|factory| match prepare_step(Rc::clone(&factory), target) {
                Ok(step) => step,
                Err(error) => {
                    eprintln!(
                        "resource {:?} could not check a build task for {target:?}: {error:#}",
                        factory.owner
                    );
                    None
                }
            })
            .collect();
        Job {
            steps,
            pending: None,
        }
    }

    pub(super) fn stop(&self, name: &str) {
        self.factories
            .borrow_mut()
            .retain(|_, entry| entry.owner.as_ref() != name);
        let mut jobs = self.jobs.borrow_mut();
        jobs.remove(name);
        for job in jobs.values_mut() {
            if let Some(pending) = &job.pending
                && pending.owner.as_ref() == name
            {
                let mut done = pending.done.borrow_mut();
                if done.is_none() {
                    *done = Some(Err(format!("build task provider {name:?} stopped")));
                }
            }
        }
    }
}

fn prepare_step(factory: Rc<Factory>, target: &str) -> mlua::Result<Option<BuildStep>> {
    let (Some(lua), Some(references)) = (factory.callback.lua(), factory.references.upgrade())
    else {
        return Ok(None);
    };
    let first = |result: Option<Value>| match result {
        Some(Value::Table(values)) => values.raw_get::<Value>(1),
        _ => Ok(Value::Nil),
    };
    let Value::Table(provider) = first(factory.callback.call(MultiValue::new())?)? else {
        return Ok(None);
    };
    let check = callable(&provider.raw_get("shouldBuild")?)?;
    let Some(check) = check
        .map(|check| references.retain_value(&lua, &check))
        .transpose()?
        .flatten()
    else {
        return Ok(None);
    };
    let target = MultiValue::from_vec(vec![Value::String(lua.create_string(target)?)]);
    if !matches!(first(check.call(target)?)?, Value::Boolean(true)) {
        return Ok(None);
    }
    let callback = callable(&provider.raw_get("build")?)?
        .map(|build| references.retain_value(&lua, &build))
        .transpose()?
        .flatten();
    Ok(Some(BuildStep { factory, callback }))
}

impl BuildStep {
    fn start(self, target: &str) -> Result<PendingStep> {
        let callback = self.callback.context("No build function was configured.")?;
        let Some(lua) = self.factory.callback.lua() else {
            bail!(
                "Resource build task provider {:?} stopped",
                self.factory.owner
            );
        };
        let pending = PendingStep {
            owner: Rc::clone(&self.factory.owner),
            done: Rc::default(),
        };
        let done = Rc::clone(&pending.done);
        let completion =
            lua.create_function(move |_, (success, status): (bool, Option<LuaString>)| {
                let mut done = done.borrow_mut();
                if done.is_none() {
                    *done = Some(if success {
                        Ok(())
                    } else {
                        Err(status.map_or_else(String::new, |status| status.to_string_lossy()))
                    });
                }
                Ok(())
            })?;
        let done = Rc::clone(&pending.done);
        let args = MultiValue::from_vec(vec![
            Value::String(lua.create_string(target)?),
            Value::Function(completion),
        ]);
        callback.start(args, move |error| {
            done.borrow_mut()
                .get_or_insert_with(|| Err(error.to_owned()));
        })?;
        Ok(pending)
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    owner: &str,
    references: &Rc<References>,
    get_reference: &Function,
) -> mlua::Result<Function> {
    let references = Rc::clone(references);
    let owner: Rc<str> = Rc::from(owner);
    let raw = lua.create_function(
        move |_, (id, identity): (Option<LuaString>, Option<LuaString>)| {
            let id = required_string(id, HASH, 0)?;
            let identity = required_string(identity, HASH, 1)?;
            let mut key = c_string(&id.as_bytes()).to_vec();
            key.push(b'_');
            key.extend_from_slice(owner.as_bytes());
            let factories = &references.build_tasks().factories;
            if let Some(callback) = references.retain(&identity.as_bytes())? {
                factories.borrow_mut().insert(
                    key,
                    Rc::new(Factory {
                        owner: Rc::clone(&owner),
                        references: Rc::downgrade(&references),
                        callback,
                    }),
                );
            } else {
                factories.borrow_mut().remove(&key);
            }
            Ok(false)
        },
    )?;
    let named: Function = crate::scripting::builtin::load!(lua, "Resource build task factory native", "local raw, text, ref = ...; return function(id, factory) return raw(text(id), ref(factory)) end")?
        .call((&raw, string_argument(lua)?, get_reference))?;
    globals.raw_set("RegisterResourceBuildTaskFactory", named)?;
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumed_build_can_cancel_another_waiting_target() -> Result<()> {
        let references = Rc::new(References::default());
        let lua = crate::scripting::test_vm_for("provider", 1, &references, &Rc::default())?;
        let globals = lua.globals();
        let make = lua.create_function(|lua, callback: Value| {
            super::super::references::encode_callable(lua, &callback)
        })?;
        register(&lua, &globals, "provider", &references, &make)?;
        let registry = Rc::clone(&references);
        globals.raw_set(
            "CancelOther",
            lua.create_function(move |_, ()| {
                registry.build_tasks().stop("other");
                Ok(())
            })?,
        )?;
        lua.load(
            r#"
            RegisterResourceBuildTaskFactory("a", function()
                return {
                    shouldBuild = function() return true end,
                    build = function(name, finish)
                        if name == "target" then ResumeTarget = finish end
                    end
                }
            end)
            RegisterResourceBuildTaskFactory("b", function()
                return {
                    shouldBuild = function() return true end,
                    build = function(name, finish)
                        CancelOther()
                        finish(true)
                    end
                }
            end)
        "#,
        )
        .exec()?;
        let tasks = references.build_tasks();
        for _ in 0..3 {
            for name in ["other", "target"] {
                assert!(matches!(tasks.poll(name)?, BuildState::Pending));
            }
        }
        lua.load("ResumeTarget(true)").exec()?;
        assert!(matches!(tasks.poll("target")?, BuildState::Ready));
        assert!(tasks.jobs.borrow().is_empty());
        Ok(())
    }
}
