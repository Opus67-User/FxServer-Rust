use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, ObjectLike, Table, Value};

use super::{
    arguments::{c_string, string_argument},
    build_tasks::BuildTasks,
};
use crate::scripting::{
    library, messagepack,
    remote::{Host as RemoteHost, Hosts},
    script_host::{self, Host},
};

const ASYNC_RESULT: &str = "__cfx_async_retval";
const REFERENCE: &str = "__cfx_functionReference";

#[derive(Default)]
pub(in crate::scripting) struct References {
    hosts: RefCell<HashMap<Rc<str>, Rc<Host>>>,
    next_generation: Cell<u64>,
    pub(in crate::scripting) remote: Hosts,
    foreign: RefCell<Vec<ForeignRuntime>>,
    build_tasks: BuildTasks,
}

struct ForeignRuntime {
    host: &'static str,
    resource: Rc<str>,
    instance: i32,
    generation: u64,
}

pub(in crate::scripting) struct ForeignReference {
    pub(in crate::scripting) resource: Rc<str>,
    pub(in crate::scripting) instance: i32,
    pub(in crate::scripting) id: i32,
}

enum Target {
    Script(Rc<Host>, i32),
    Foreign(Rc<RemoteHost>, ForeignReference),
}

pub(in crate::scripting) struct RetainedReference(Option<Target>);

impl Target {
    fn call(&self, payload: &[u8]) -> mlua::Result<Option<Vec<u8>>> {
        let resource = match self {
            Self::Script(host, _) => &host.name,
            Self::Foreign(_, reference) => &reference.resource,
        };
        let _watch = crate::watchdog::resource(resource, || "command or handler".into());
        match self {
            Self::Script(host, id) => Ok(host
                .call_reference(*id, payload)?
                .map(|result| result.as_bytes().to_vec())),
            Self::Foreign(host, reference) => host.call(reference, payload),
        }
    }

    fn delete(self) -> mlua::Result<()> {
        match self {
            Self::Script(host, id) => host.delete_reference(id),
            Self::Foreign(host, reference) => {
                host.release(reference);
                Ok(())
            }
        }
    }

    fn lua(&self) -> Option<Lua> {
        match self {
            Self::Script(host, _) => host.lua(),
            Self::Foreign(host, reference) => host.lua(&reference.resource),
        }
    }
}

impl Drop for RetainedReference {
    fn drop(&mut self) {
        if let Some(target) = self.0.take()
            && let Err(error) = target.delete()
        {
            crate::console::error!("could not release a function reference: {error}");
        }
    }
}

impl RetainedReference {
    pub(in crate::scripting) fn lua(&self) -> Option<Lua> {
        self.0.as_ref()?.lua()
    }

    pub(in crate::scripting) fn call(&self, arguments: MultiValue) -> mlua::Result<Option<Value>> {
        let (Some(target), Some(lua)) = (&self.0, self.lua()) else {
            return Ok(None);
        };
        let payload = messagepack::pack_local(&lua, arguments)?;
        match target.call(&payload)?.as_deref() {
            None | Some([] | [0xc0]) => Ok(None),
            Some(result) => messagepack::unpack(&lua, result).map(Some),
        }
    }

    pub(in crate::scripting) fn notify(&self, arguments: MultiValue) -> mlua::Result<()> {
        let (Some(target), Some(lua)) = (&self.0, self.lua()) else {
            return Ok(());
        };
        let payload = messagepack::pack_local(&lua, arguments)?;
        target.call(&payload).map(drop)
    }

    pub(in crate::scripting) fn start(
        &self,
        arguments: MultiValue,
        on_failure: impl Fn(&str) + 'static,
    ) -> mlua::Result<()> {
        let Some(result) = self.call(arguments)? else {
            on_failure("the script function failed");
            return Ok(());
        };
        let Value::Table(result) = result else {
            return Ok(());
        };
        let Value::Table(pending) = result.raw_get(1)? else {
            return Ok(());
        };
        let subscribe: Value = pending.raw_get(ASYNC_RESULT)?;
        let (Value::Table(subscribe), Some(lua)) = (subscribe, self.lua()) else {
            return Ok(());
        };
        let finished = lua.create_function(move |lua, (result, error): (Value, Value)| {
            if result.is_nil()
                && let Some(error) = error.as_string()
            {
                let error = error.to_string_lossy();
                script_host::trace(lua, &error);
                on_failure(&error);
            }
            Ok(())
        })?;
        subscribe.call(finished)
    }
}

impl References {
    pub(in crate::scripting) fn build_tasks(&self) -> &BuildTasks {
        &self.build_tasks
    }

    pub(in crate::scripting) fn remove_resource(&self, name: &str) {
        let host = self.hosts.borrow_mut().remove(name);
        for (reference, copies) in host.map(|host| host.close()).unwrap_or_default() {
            for _ in 0..copies {
                if let Err(error) = self.release_raw(&reference) {
                    crate::console::error!("could not release a function reference: {error}");
                }
            }
        }
        self.foreign
            .borrow_mut()
            .retain(|runtime| *runtime.resource != *name);
        self.build_tasks.stop(name);
    }

    fn target(&self, reference: &[u8]) -> Option<Target> {
        let reference = std::str::from_utf8(c_string(reference)).ok()?;
        let mut fields = reference.splitn(3, ':');
        let name = fields.next()?;
        let instance = fields.next()?.parse::<i32>().ok()?;
        let id = fields.next()?.parse::<i32>().ok()?;
        let host = Rc::clone(self.hosts.borrow().get(name)?);
        if host.instance == instance {
            return Some(Target::Script(host, id));
        }
        let foreign = self.remote.find(name)?;
        let reference = ForeignReference {
            resource: Rc::clone(&host.name),
            instance,
            id,
        };
        Some(Target::Foreign(foreign, reference))
    }

    fn duplicate(&self, reference: &[u8]) -> mlua::Result<Option<String>> {
        Ok(match self.target(reference) {
            Some(Target::Script(host, id)) => Some(host.identity(host.duplicate_reference(id)?)),
            Some(Target::Foreign(host, reference)) => {
                host.retain(&reference)?;
                let ForeignReference {
                    resource,
                    instance,
                    id,
                } = reference;
                Some(format!("{resource}:{instance}:{id}"))
            }
            None => None,
        })
    }

    pub(in crate::scripting) fn retain(
        &self,
        reference: &[u8],
    ) -> mlua::Result<Option<RetainedReference>> {
        let Some(target) = self.target(reference) else {
            return Ok(None);
        };
        match &target {
            Target::Script(host, id) => {
                if host.duplicate_reference(*id)? != *id {
                    return Ok(None);
                }
            }
            Target::Foreign(host, reference) => host.retain(reference)?,
        }
        Ok(Some(RetainedReference(Some(target))))
    }

    pub(in crate::scripting) fn retain_value(
        &self,
        lua: &Lua,
        callback: &Value,
    ) -> mlua::Result<Option<RetainedReference>> {
        let reference = match callback {
            Value::Table(table) => table.raw_get::<Option<LuaString>>(REFERENCE)?,
            callback => encode_callable(lua, callback)?,
        };
        reference.map_or(Ok(None), |reference| self.retain(&reference.as_bytes()))
    }

    pub(in crate::scripting) fn generation(&self) -> u64 {
        self.next_generation.get()
    }

    fn next_generation(&self) -> u64 {
        let generation = self.next_generation.get();
        self.next_generation.set(generation + 1);
        generation
    }

    pub(in crate::scripting) fn add_foreign(
        &self,
        host: &'static str,
        resource: Rc<str>,
        instance: i32,
    ) {
        let generation = self.next_generation();
        self.foreign.borrow_mut().push(ForeignRuntime {
            host,
            resource,
            instance,
            generation,
        });
    }

    pub(in crate::scripting) fn runtimes_since(
        &self,
        generation: u64,
        asking: &str,
    ) -> Vec<(Rc<str>, i32)> {
        let hosts = self.hosts.borrow();
        let foreign = self.foreign.borrow();
        let own = hosts
            .values()
            .filter(|host| host.generation >= generation)
            .map(|host| (Rc::clone(&host.name), host.instance));
        let others = foreign
            .iter()
            .filter(|runtime| runtime.host != asking && runtime.generation >= generation)
            .map(|runtime| (Rc::clone(&runtime.resource), runtime.instance));
        own.chain(others).collect()
    }

    pub(in crate::scripting) fn retain_raw(&self, reference: &[u8]) -> mlua::Result<()> {
        self.duplicate(reference).map(drop)
    }

    pub(in crate::scripting) fn release_raw(&self, reference: &[u8]) -> mlua::Result<()> {
        self.target(reference).map_or(Ok(()), Target::delete)
    }

    pub(in crate::scripting) fn invoke_raw(
        &self,
        reference: &[u8],
        payload: &[u8],
    ) -> mlua::Result<Option<Vec<u8>>> {
        self.target(reference)
            .ok_or_else(unknown_reference)?
            .call(payload)
    }
}

fn text(convert: &Function, value: Value) -> mlua::Result<Option<LuaString>> {
    match value {
        Value::String(text) => Ok(Some(text)),
        value => convert.call(value),
    }
}

pub(in crate::scripting) fn unknown_reference() -> Error {
    Error::runtime("Execution of function reference in script host failed: ")
}

pub(super) fn callable(value: &Value) -> mlua::Result<Option<Value>> {
    Ok(match value {
        Value::Function(_) => Some(value.clone()),
        Value::Table(table) if !table.raw_get::<Value>(REFERENCE)?.is_nil() => Some(value.clone()),
        _ => None,
    })
}

pub(in crate::scripting) fn encode_callable(
    lua: &Lua,
    value: &Value,
) -> mlua::Result<Option<LuaString>> {
    if callable(value)?.is_none() {
        return Ok(None);
    }
    script_host::current(lua).map_or(Ok(None), |host| host.reference(value))
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    name: &str,
    references: &Rc<References>,
) -> mlua::Result<Function> {
    let generation = references.next_generation();
    let instance = globals.raw_get::<Function>("GetInstanceId")?.call(())?;
    let host = script_host::register(lua, name, instance, generation)?;
    globals.raw_set(
        "GetInvokingResource",
        lua.create_function(|_, ()| {
            Ok(script_host::invoking_resource().map(|name| name.to_string()))
        })?,
    )?;

    let registry = Rc::clone(references);
    let stringify = string_argument(lua)?;
    let holder = Rc::clone(&host);
    globals.raw_set(
        "DuplicateFunctionReference",
        lua.create_function(move |_, reference: Value| {
            let Some(reference) = text(&stringify, reference)? else {
                return Ok(None);
            };
            let copy = registry.duplicate(&reference.as_bytes())?;
            if copy.is_some() {
                holder.hold(c_string(&reference.as_bytes()));
            }
            Ok(copy)
        })?,
    )?;

    let registry = Rc::clone(references);
    let stringify = string_argument(lua)?;
    let holder = Rc::clone(&host);
    globals.raw_set(
        "DeleteFunctionReference",
        lua.create_function(move |_, reference: Value| {
            let reference = text(&stringify, reference)?;
            if let Some(reference) = reference.filter(|_| holder.lua().is_some()) {
                holder.let_go(c_string(&reference.as_bytes()));
                registry.release_raw(&reference.as_bytes())?;
            }
            Ok(false)
        })?,
    )?;

    let citizen: Table = globals.raw_get("Citizen")?;
    let current = Rc::clone(&host);
    citizen.raw_set(
        "CanonicalizeRef",
        lua.create_function(move |lua, arguments: MultiValue| {
            let id = library::integer(lua, &library::called_name(lua), 1, &arguments)?;
            Ok(current.identity(id as i32))
        })?,
    )?;
    let registry = Rc::clone(references);
    citizen.raw_set(
        "InvokeFunctionReference",
        lua.create_function(move |lua, arguments: MultiValue| {
            let string = |position: usize| match arguments.get(position - 1) {
                Some(Value::String(text)) => Ok(text.clone()),
                _ => library::string(lua, &library::called_name(lua), position, &arguments),
            };
            let body = string(2)?;
            let reference = string(1)?;
            if let Some(Target::Script(host, id)) = registry.target(&reference.as_bytes()) {
                return host
                    .call_reference(id, &body.as_bytes())?
                    .map(|result| lua.create_string(result.as_bytes()))
                    .transpose();
            }
            registry
                .invoke_raw(&reference.as_bytes(), &body.as_bytes())?
                .map(|result| lua.create_string(result))
                .transpose()
        })?,
    )?;
    references.hosts.borrow_mut().insert(Rc::from(name), host);
    lua.create_function(|lua, callback: Value| encode_callable(lua, &callback))
}
