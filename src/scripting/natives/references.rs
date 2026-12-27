use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    rc::{Rc, Weak},
};

use mlua::{
    Error, Function, IntoLuaMulti, Lua, LuaString, MultiValue, Table, Thread, Value, WeakLua,
    thread::ThreadStatus,
};

use super::stack_trace;
use super::{
    arguments::{c_string, string_argument},
    build_tasks::BuildTasks,
};
use crate::scripting::{csharp::Host, error_text, messagepack, scheduler};

const MAX_CALL_DEPTH: usize = 256;
const PACKED_NIL: u8 = 0xc0;

struct Runtime {
    lua: WeakLua,
    name: Rc<str>,
    instance: i32,
    generation: u64,
    runtime_exports: Table,
    manifest_exports: HashSet<Vec<u8>>,
    callbacks: Table,
    next_ref: Rc<Cell<i32>>,
    active: Cell<bool>,
}

impl Runtime {
    fn identity(&self, id: i32) -> String {
        format!("{}:{}:{id}", self.name, self.instance)
    }

    fn add_reference(&self, lua: &Lua, callback: &Function, copies: i64) -> mlua::Result<i32> {
        let id = self.next_ref.get();
        let next = id
            .checked_add(1)
            .ok_or_else(|| Error::runtime("function reference limit reached"))?;
        let entry = lua.create_table_with_capacity(2, 0)?;
        entry.raw_set(1, callback)?;
        entry.raw_set(2, copies)?;
        self.callbacks.raw_set(id, entry)?;
        self.next_ref.set(next);
        Ok(id)
    }

    fn duplicate(&self, id: i32) -> mlua::Result<String> {
        let Some(entry) = self.callbacks.raw_get::<Option<Table>>(id)? else {
            return Ok(self.identity(-1));
        };
        let copies: i64 = entry.raw_get(2)?;
        let next = copies
            .checked_add(1)
            .ok_or_else(|| Error::runtime("function reference copy limit reached"))?;
        entry.raw_set(2, next)?;
        Ok(self.identity(id))
    }

    fn delete(&self, id: i32) -> mlua::Result<()> {
        if let Some(entry) = self.callbacks.raw_get::<Option<Table>>(id)? {
            let copies: i64 = entry.raw_get(2)?;
            if copies <= 1 {
                self.callbacks.raw_set(id, Value::Nil)?;
            } else {
                entry.raw_set(2, copies - 1)?;
            }
        }
        Ok(())
    }

    fn callback(&self, id: i32) -> mlua::Result<Option<Function>> {
        if !self.active.get() {
            return Ok(None);
        }
        self.callbacks
            .raw_get::<Option<Table>>(id)?
            .map(|entry| entry.raw_get(1))
            .transpose()
    }

    fn export(&self, lua: &Lua, owner: &[u8], name: &[u8]) -> mlua::Result<Option<Function>> {
        let key = lua.create_string(name)?;
        let direct = owner == self.name.as_bytes() || owner == b"txAdmin";
        let registered = self.runtime_exports.raw_get::<Option<Function>>(&key)?;
        if direct && registered.is_some() {
            return Ok(registered);
        }
        if direct
            && self.manifest_exports.contains(name)
            && let Value::Function(callback) = lua.globals().raw_get::<Value>(&key)?
        {
            return Ok(Some(callback));
        }
        let Some(resolver) =
            lua.named_registry_value::<Option<Function>>("resolve_event_export")?
        else {
            return Ok(None);
        };
        resolver.call((
            if direct {
                lua.create_string(self.name.as_bytes())?
            } else {
                lua.create_string(owner)?
            },
            key,
        ))
    }
}

#[derive(Default)]
pub(in crate::scripting) struct References {
    runtimes: RefCell<HashMap<Rc<str>, Rc<Runtime>>>,
    reference_ids: RefCell<HashMap<Rc<str>, Rc<Cell<i32>>>>,
    next_generation: Cell<u64>,
    callers: RefCell<Vec<Rc<str>>>,
    pub(in crate::scripting) host: RefCell<Weak<Host>>,
    build_tasks: BuildTasks,
    ready_callers: RefCell<VecDeque<scheduler::Awaited>>,
    resuming_callers: Cell<bool>,
}

pub(in crate::scripting) struct ForeignReference {
    pub(in crate::scripting) resource: Rc<str>,
    pub(in crate::scripting) instance: i32,
    pub(in crate::scripting) id: i32,
}

pub(super) struct RetainedReference {
    runtime: Rc<Runtime>,
    id: i32,
}

struct TransferContext {
    registry: Weak<References>,
    current: Weak<Runtime>,
    wrapper: Function,
    index: Function,
    newindex: Function,
}

enum Invocation {
    Complete(Vec<u8>),
    Pending {
        owner: WeakLua,
        result: Rc<RefCell<PendingResult>>,
    },
}

#[derive(Default)]
struct PendingResult {
    value: Option<Result<Vec<u8>, String>>,
    callback: Option<Function>,
    waiter: Option<scheduler::Awaited>,
}

impl Drop for RetainedReference {
    fn drop(&mut self) {
        if self.runtime.lua.try_upgrade().is_some() && self.runtime.active.get() {
            let _ = self.runtime.delete(self.id);
        }
    }
}

impl RetainedReference {
    pub(super) fn resolve(&self) -> mlua::Result<Option<(Lua, Function)>> {
        let Some(lua) = self.runtime.lua.try_upgrade() else {
            return Ok(None);
        };
        Ok(self
            .runtime
            .callback(self.id)?
            .map(|callback| (lua, callback)))
    }
}

impl References {
    pub(in crate::scripting) fn build_tasks(&self) -> &BuildTasks {
        &self.build_tasks
    }

    pub(in crate::scripting) fn remove_resource(&self, name: &str) {
        if let Some(runtime) = self.runtimes.borrow_mut().remove(name) {
            runtime.active.set(false);
        }
        self.build_tasks.stop(name);
    }

    pub(super) fn retain(&self, reference: &[u8]) -> mlua::Result<Option<RetainedReference>> {
        let Some((runtime, id)) = self.lookup(reference) else {
            return Ok(None);
        };
        if runtime.callback(id)?.is_none() {
            return Ok(None);
        }
        runtime.duplicate(id)?;
        Ok(Some(RetainedReference { runtime, id }))
    }

    fn parse(&self, reference: &[u8]) -> Option<(Rc<Runtime>, i32, i32)> {
        let reference = std::str::from_utf8(c_string(reference)).ok()?;
        let mut fields = reference.splitn(3, ':');
        let name = fields.next()?;
        let instance = fields.next()?.parse::<i32>().ok()?;
        let id = fields.next()?.parse::<i32>().ok()?;
        let runtime = self.runtimes.borrow().get(name)?.clone();
        Some((runtime, instance, id))
    }

    fn foreign(&self, reference: &[u8]) -> Option<(Rc<Host>, ForeignReference)> {
        let host = self.host.borrow().upgrade()?;
        let (runtime, instance, id) = self.parse(reference)?;
        if runtime.instance == instance {
            return None;
        }
        host.lua(&runtime.name)?;
        let reference = ForeignReference {
            resource: Rc::clone(&runtime.name),
            instance,
            id,
        };
        Some((host, reference))
    }

    fn lookup(&self, reference: &[u8]) -> Option<(Rc<Runtime>, i32)> {
        let (runtime, instance, id) = self.parse(reference)?;
        let lua = runtime.lua.try_upgrade()?;
        if runtime.instance == instance {
            return Some((runtime, id));
        }
        let (host, reference) = self.foreign(reference)?;
        let callback = host.callback(&lua, reference).ok()?;
        let id = runtime.add_reference(&lua, &callback, 0).ok()?;
        Some((runtime, id))
    }

    pub(in crate::scripting) fn generation(&self) -> u64 {
        self.next_generation.get()
    }

    pub(in crate::scripting) fn runtimes_since(&self, generation: u64) -> Vec<(Rc<str>, i32)> {
        self.runtimes
            .borrow()
            .values()
            .filter(|runtime| runtime.generation >= generation)
            .map(|runtime| (Rc::clone(&runtime.name), runtime.instance))
            .collect()
    }

    pub(in crate::scripting) fn retain_raw(&self, reference: &[u8]) -> mlua::Result<()> {
        match self.lookup(reference) {
            Some((runtime, id)) => runtime.duplicate(id).map(drop),
            None => Ok(()),
        }
    }

    pub(in crate::scripting) fn release_raw(&self, reference: &[u8]) -> mlua::Result<()> {
        if let Some((host, reference)) = self.foreign(reference) {
            host.release(reference);
            return Ok(());
        }
        match self.lookup(reference) {
            Some((runtime, id)) => runtime.delete(id),
            None => Ok(()),
        }
    }

    pub(in crate::scripting) fn invoke_raw(
        self: &Rc<Self>,
        caller: &Rc<str>,
        reference: &[u8],
        payload: &[u8],
    ) -> mlua::Result<Option<Vec<u8>>> {
        if let Some((host, reference)) = self.foreign(reference) {
            return host.call(&reference, payload);
        }
        let Some((runtime, id)) = self.lookup(reference) else {
            return Ok(None);
        };
        let lua = runtime.lua.try_upgrade().ok_or_else(unknown_reference)?;
        let result = self.invoke(caller, &runtime, id, payload)?.raw(&lua)?;
        Ok(Some(result.as_bytes().to_vec()))
    }

    pub(in crate::scripting) fn answer_export(
        &self,
        export: &[u8],
        payload: &[u8],
    ) -> mlua::Result<()> {
        let owner = |runtime: &Rc<Runtime>| {
            export
                .strip_prefix(runtime.name.as_bytes())
                .is_some_and(|rest| rest.starts_with(b"_"))
        };
        let runtime = {
            let runtimes = self.runtimes.borrow();
            let candidates = runtimes.values().filter(|runtime| owner(runtime));
            candidates.max_by_key(|runtime| runtime.name.len()).cloned()
        };
        let Some(runtime) = runtime else {
            return Ok(());
        };
        let host = self.host.borrow().upgrade();
        if host.is_some_and(|host| host.lua(&runtime.name).is_some()) {
            return Ok(());
        }
        let Some(lua) = runtime.lua.try_upgrade() else {
            return Ok(());
        };
        let name = &export[runtime.name.len() + 1..];
        let Some(callback) = runtime.export(&lua, runtime.name.as_bytes(), name)? else {
            return Ok(());
        };
        if let Value::Table(args) = messagepack::unpack(&lua, payload)?
            && let Some(receiver) = callable(&lua, &args.raw_get(1)?)?
        {
            run(&lua, receiver, callback)?;
        }
        Ok(())
    }

    fn invoke(
        self: &Rc<Self>,
        caller: &Rc<str>,
        runtime: &Runtime,
        id: i32,
        payload: &[u8],
    ) -> mlua::Result<Invocation> {
        if !runtime.active.get() {
            return Err(unknown_reference());
        }
        let lua = runtime.lua.try_upgrade().ok_or_else(unknown_reference)?;
        let Some(callback) = runtime.callback(id)? else {
            eprintln!(
                "resource {:?}: Invalid ref call attempt: {id}",
                runtime.name
            );
            return Ok(Invocation::Complete(vec![PACKED_NIL]));
        };
        if payload.len() > messagepack::MAX_BYTES {
            return Err(Error::runtime(
                "function reference payload exceeds the script limit",
            ));
        }
        let args = messagepack::unpack_table(&lua, payload)?;
        let count = args.raw_len();
        let pending = Rc::new(RefCell::new(PendingResult::default()));
        let completion = Rc::clone(&pending);
        let owner = lua.weak();
        let weak = lua.weak();
        let name = Rc::clone(&runtime.name);
        let registry = Rc::clone(self);
        let complete = move |result: mlua::Result<Table>| {
            let Some(lua) = weak.try_upgrade() else {
                return;
            };
            let encoded = result
                .and_then(|values| messagepack::pack_results(&lua, values))
                .map_err(|error| {
                    eprintln!("resource {name:?} function reference failed: {error:#}");
                    format!("SCRIPT ERROR: {}", error_text(&error))
                });
            let (callback, waiter) = {
                let mut pending = completion.borrow_mut();
                pending.value = Some(encoded.clone());
                (pending.callback.take(), pending.waiter.take())
            };
            if let Some(callback) = callback
                && let Err(error) = send_result(&lua, &callback, &encoded)
            {
                eprintln!(
                    "resource {name:?} could not deliver function reference results: {error:#}"
                );
            }
            if let Some(waiter) = waiter {
                registry.resume_caller(waiter);
            }
        };
        match self.start(
            &lua,
            Some(Rc::clone(caller)),
            callback,
            (args, count),
            complete,
        )? {
            Some(values) => Ok(Invocation::Complete(encode_result(
                &lua,
                &runtime.name,
                values,
            )?)),
            None => Ok(Invocation::Pending {
                owner,
                result: pending,
            }),
        }
    }

    fn resume_caller(&self, waiter: scheduler::Awaited) {
        self.ready_callers.borrow_mut().push_back(waiter);
        if self.resuming_callers.replace(true) {
            return;
        }
        loop {
            let waiter = self.ready_callers.borrow_mut().pop_front();
            let Some(waiter) = waiter else {
                break;
            };
            waiter.wake();
        }
        self.resuming_callers.set(false);
    }

    pub(in crate::scripting) fn start_callback(
        self: &Rc<Self>,
        lua: &Lua,
        caller: Option<Rc<str>>,
        callback: Function,
        args: MultiValue,
        on_done: impl FnOnce(mlua::Result<MultiValue>) + 'static,
    ) -> mlua::Result<Option<mlua::Result<MultiValue>>> {
        let count = args.len();
        let entries = lua.create_table_with_capacity(count, 0)?;
        for (index, value) in args.into_iter().enumerate() {
            entries.raw_set(index + 1, value)?;
        }
        let values = |result: mlua::Result<Table>| {
            result.and_then(|values| messagepack::table_values(&values))
        };
        let on_done = move |result| on_done(values(result));
        let done = self.start(lua, caller, callback, (entries, count), on_done)?;
        Ok(done.map(values))
    }

    fn start(
        self: &Rc<Self>,
        lua: &Lua,
        caller: Option<Rc<str>>,
        callback: Function,
        args: (Table, usize),
        on_done: impl FnOnce(mlua::Result<Table>) + 'static,
    ) -> mlua::Result<Option<mlua::Result<Table>>> {
        let (thread, body, id) = reference_thread(lua, callback, args)?;
        let on_done = |result: mlua::Result<MultiValue>| on_done(result.and_then(results));
        let owner = lua
            .app_data_ref::<TransferContext>()
            .and_then(|context| context.current.upgrade())
            .map(|runtime| Rc::clone(&runtime.name));
        let _watch = owner
            .as_deref()
            .and_then(|name| crate::watchdog::resource(name, || "Lua callback".into()));
        match self.scope(caller.as_ref(), || thread.resume::<MultiValue>((body, id))) {
            Ok(values) if thread.status() == ThreadStatus::Resumable => {
                let registry = Rc::clone(self);
                scheduler::schedule_resume(
                    lua,
                    thread,
                    values,
                    move |thread, values| {
                        let _watch = owner.as_deref().and_then(|name| {
                            crate::watchdog::resource(name, || "resumed Lua callback".into())
                        });
                        registry.scope(caller.as_ref(), || thread.resume(values))
                    },
                    on_done,
                )?;
                Ok(None)
            }
            result => Ok(Some(result.and_then(results))),
        }
    }

    pub(super) fn scope<T>(
        &self,
        caller: Option<&Rc<str>>,
        operation: impl FnOnce() -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        if self.callers.borrow().len() >= MAX_CALL_DEPTH {
            return Err(Error::runtime("function reference nesting limit exceeded"));
        }
        if let Some(caller) = caller {
            self.callers.borrow_mut().push(Rc::clone(caller));
        }
        let result = operation();
        if caller.is_some() {
            self.callers.borrow_mut().pop();
        }
        result
    }

    fn lookup_export(
        &self,
        owner: &[u8],
        resources: &Weak<crate::scripting::ScriptResources>,
    ) -> Option<Rc<Runtime>> {
        let owner = std::str::from_utf8(owner).ok()?;
        let owner = if owner == "txAdmin" { "monitor" } else { owner };
        let found = self.runtimes.borrow().get(owner).cloned();
        found.or_else(|| {
            let (provider, _) = resources.upgrade()?.find(owner)?;
            self.runtimes.borrow().get(&provider).cloned()
        })
    }
}

const REFERENCE_CALL: &str = "reference_call";

fn reference_thread(
    lua: &Lua,
    callback: Function,
    args: (Table, usize),
) -> mlua::Result<(Thread, Function, i64)> {
    let prepare = lua.named_registry_value::<Function>(REFERENCE_CALL)?;
    let body = prepare.call((callback, args.0, args.1))?;
    let (thread, id) = scheduler::boundary_thread(lua)?;
    Ok((thread, body, id))
}

fn results(returned: MultiValue) -> mlua::Result<Table> {
    match returned.into_iter().next() {
        Some(Value::Table(values)) => Ok(values),
        Some(Value::String(reason)) => Err(Error::runtime(reason.to_string_lossy())),
        _ => Err(unknown_reference()),
    }
}

pub(super) fn run(lua: &Lua, callback: Function, args: impl IntoLuaMulti) -> mlua::Result<()> {
    let args = args.into_lua_multi(lua)?;
    let count = args.len();
    let args = (lua.create_sequence_from(args)?, count);
    let (thread, body, id) = reference_thread(lua, callback, args)?;
    let values = thread.resume::<MultiValue>((body, id))?;
    if thread.status() != ThreadStatus::Resumable {
        return results(values).map(drop);
    }
    scheduler::schedule_resume(
        lua,
        thread,
        values,
        |thread, values| thread.resume(values),
        |result| {
            if let Err(error) = result.and_then(results) {
                crate::console::error!("Lua callback failed: {error:#}");
            }
        },
    )
}

pub(in crate::scripting) fn register_calls(lua: &Lua) -> mlua::Result<()> {
    let prepare: Function = crate::scripting::builtin::REFERENCE_CALL
        .load(lua)?
        .call(lua.create_function(format_failure)?)?;
    lua.set_named_registry_value(REFERENCE_CALL, prepare)
}

fn format_failure(lua: &Lua, error: Value) -> mlua::Result<LuaString> {
    let text = match crate::scripting::error_value(lua, error)? {
        Value::String(text) => text,
        error => lua.create_string(error.to_string()?)?,
    };
    let trace =
        crate::scripting::traceback::format(lua, (Value::String(text), Value::Nil, Value::Nil))?;
    let error = Error::runtime(trace.to_string()?);
    match scheduler::without_runtime_frames(&error) {
        Error::RuntimeError(text) => lua.create_string(text),
        error => Err(error),
    }
}

pub(in crate::scripting) fn unknown_reference() -> Error {
    Error::runtime("Execution of function reference in script host failed: ")
}

impl Invocation {
    fn raw(self, lua: &Lua) -> mlua::Result<LuaString> {
        let payload = match self {
            Self::Complete(payload) => payload,
            Self::Pending { owner, result } => {
                let owner = owner.try_upgrade().ok_or_else(unknown_reference)?;
                let async_callback = owner.create_function(move |lua, callback: Value| {
                    let callback = callable(lua, &callback)?.ok_or_else(unknown_reference)?;
                    let encoded = {
                        let mut pending = result.borrow_mut();
                        match &pending.value {
                            Some(value) => value.clone(),
                            None => {
                                pending.callback = Some(callback);
                                return Ok(());
                            }
                        }
                    };
                    send_result(lua, &callback, &encoded)
                })?;
                let entry = owner.create_table()?;
                entry.raw_set("__cfx_async_retval", async_callback)?;
                messagepack::pack_for(&owner, MultiValue::from_vec(vec![Value::Table(entry)]))?
            }
        };
        lua.create_string(payload)
    }

    fn poll(self, lua: &Lua, export: Option<(String, String)>) -> mlua::Result<Function> {
        let failure = move |lua: &Lua, reason: Option<&str>| {
            match (&export, reason) {
            (Some((name, resource)), reason) => (
                Value::Nil,
                format!(
                    "\n^5 An error occurred while calling export `{name}` in resource `{resource}`:\n  {}\n^5 ---",
                    reason.unwrap_or("nil")
                ),
            )
                .into_lua_multi(lua),
            (None, Some(reason)) => Err(Error::runtime(reason)),
            (None, None) => Err(unknown_reference()),
        }
        };
        lua.create_function(move |lua, ()| {
            let mut result;
            let payload = match &self {
                Self::Complete(payload) => payload,
                Self::Pending {
                    result: pending, ..
                } => {
                    result = pending.borrow_mut();
                    if result.value.is_none() {
                        let waiter = result.waiter.get_or_insert_with(Default::default);
                        return Ok(MultiValue::from_vec(vec![
                            Value::Boolean(false),
                            Value::UserData(lua.create_userdata(waiter.clone())?),
                        ]));
                    }
                    let completed = result.value.as_ref();
                    match completed.expect("completed function reference result") {
                        Ok(payload) => payload,
                        Err(reason) => return failure(lua, Some(reason)),
                    }
                }
            };
            if payload == &[PACKED_NIL] {
                return failure(lua, None);
            }
            let mut values = messagepack::unpack_values(lua, payload)?;
            values.push_front(Value::Boolean(true));
            Ok(values)
        })
    }
}

fn encode_result(lua: &Lua, name: &str, result: mlua::Result<Table>) -> mlua::Result<Vec<u8>> {
    match result {
        Ok(values) => messagepack::pack_results(lua, values),
        Err(error) => {
            eprintln!("resource {name:?} function reference failed: {error:#}");
            Ok(vec![PACKED_NIL])
        }
    }
}

fn send_result(
    lua: &Lua,
    callback: &Function,
    result: &Result<Vec<u8>, String>,
) -> mlua::Result<()> {
    let payload = match result {
        Ok(payload) => payload.as_slice(),
        Err(reason) => return callback.call((Value::Nil, reason.as_str())),
    };
    if payload == [PACKED_NIL] {
        return callback.call((Value::Nil, ""));
    }
    callback.call(messagepack::unpack(lua, payload)?)
}

pub(super) fn callable(lua: &Lua, value: &Value) -> mlua::Result<Option<Function>> {
    match value {
        Value::Function(callback) => Ok(Some(callback.clone())),
        Value::Table(table) if table.raw_get::<Value>("__cfx_functionReference")? != Value::Nil => {
            lua.load("local callback = ...; return function(...) return callback(...) end")
                .set_name("Transferred function reference")
                .call(table)
                .map(Some)
        }
        _ => Ok(None),
    }
}

pub(in crate::scripting) fn encode_callable(
    lua: &Lua,
    value: &Value,
) -> mlua::Result<Option<String>> {
    if !matches!(value, Value::Function(_) | Value::Table(_)) {
        return Ok(None);
    }
    let Some(context) = lua.app_data_ref::<TransferContext>() else {
        return Ok(None);
    };
    let Some(runtime) = context
        .current
        .upgrade()
        .filter(|runtime| runtime.active.get())
    else {
        return Ok(None);
    };
    let Some(callback) = callable(lua, value)? else {
        return Ok(None);
    };
    let id = runtime.add_reference(lua, &callback, 0)?;
    Ok(Some(runtime.identity(id)))
}

pub(in crate::scripting) fn decode_callable(lua: &Lua, reference: &[u8]) -> mlua::Result<Value> {
    let (registry, invoking, wrap, index, newindex) = {
        let context = lua
            .app_data_ref::<TransferContext>()
            .ok_or_else(unknown_reference)?;
        (
            context.registry.upgrade().ok_or_else(unknown_reference)?,
            Rc::clone(
                &context
                    .current
                    .upgrade()
                    .ok_or_else(unknown_reference)?
                    .name,
            ),
            context.wrapper.clone(),
            context.index.clone(),
            context.newindex.clone(),
        )
    };
    let lease = registry.retain(reference)?;
    let begin = lua.create_function(move |lua, (_, args): (Value, MultiValue)| {
        let _caller = stack_trace::enter_call(lua);
        let lease = lease.as_ref().ok_or_else(unknown_reference)?;
        registry
            .invoke(
                &invoking,
                &lease.runtime,
                lease.id,
                &messagepack::pack_for(lua, args)?,
            )?
            .poll(lua, None)
    })?;
    let table = lua.create_table_with_capacity(0, 1)?;
    table.raw_set("__cfx_functionReference", lua.create_string(reference)?)?;
    let meta = lua.create_table()?;
    meta.raw_set("__call", wrap.call::<Function>(begin)?)?;
    meta.raw_set("__index", index)?;
    meta.raw_set("__newindex", newindex)?;
    table.set_metatable(Some(meta))?;
    Ok(Value::Table(table))
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    name: &str,
    manifest_exports: &[Vec<u8>],
    resources: Weak<crate::scripting::ScriptResources>,
    references: &Rc<References>,
) -> mlua::Result<[(&'static str, Function); 3]> {
    let owner: Rc<str> = Rc::from(name);
    let generation = references.next_generation.get();
    references.next_generation.set(
        generation
            .checked_add(1)
            .ok_or_else(|| Error::runtime("resource runtime generation limit reached"))?,
    );
    let next_ref = Rc::clone(
        references
            .reference_ids
            .borrow_mut()
            .entry(Rc::clone(&owner))
            .or_default(),
    );
    let runtime = Rc::new(Runtime {
        lua: lua.weak(),
        name: Rc::clone(&owner),
        instance: globals.raw_get::<Function>("GetInstanceId")?.call(())?,
        generation,
        runtime_exports: lua.create_table()?,
        manifest_exports: manifest_exports.iter().cloned().collect(),
        callbacks: lua.create_table()?,
        next_ref,
        active: Cell::new(true),
    });
    let proxy = crate::scripting::builtin::REFERENCE_WAIT
        .load(lua)?
        .call::<Table>(())?;
    let wrapper: Function = proxy.raw_get("call")?;
    lua.set_app_data(TransferContext {
        registry: Rc::downgrade(references),
        current: Rc::downgrade(&runtime),
        wrapper: wrapper.clone(),
        index: proxy.raw_get("index")?,
        newindex: proxy.raw_get("newindex")?,
    });

    let registry = Rc::clone(references);
    globals.raw_set(
        "GetInvokingResource",
        lua.create_function(move |_, ()| {
            Ok(registry
                .callers
                .borrow()
                .last()
                .map(|name| name.to_string()))
        })?,
    )?;

    let registry = Rc::clone(references);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "DuplicateFunctionReference",
        lua.create_function(move |_, reference: Value| {
            let reference = stringify.call::<Option<LuaString>>(reference)?;
            reference
                .as_ref()
                .and_then(|reference| registry.lookup(&reference.as_bytes()))
                .map(|(target, id)| target.duplicate(id))
                .transpose()
        })?,
    )?;

    let registry = Rc::clone(references);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "DeleteFunctionReference",
        lua.create_function(move |_, reference: Value| {
            let reference = stringify.call::<Option<LuaString>>(reference)?;
            if let Some(reference) = reference {
                registry.release_raw(&reference.as_bytes())?;
            }
            Ok(false)
        })?,
    )?;

    let get_reference =
        lua.create_function(move |lua, callback: Value| encode_callable(lua, &callback))?;
    let current = Rc::clone(&runtime);
    let canonicalize = lua.create_function(move |_, id: i32| Ok(current.identity(id)))?;

    let registry = Rc::clone(references);
    let invoking = Rc::clone(&owner);
    let invoke_reference =
        lua.create_function(move |lua, (reference, body): (LuaString, LuaString)| {
            let _caller = stack_trace::enter_call(lua);
            let result = registry
                .invoke_raw(&invoking, &reference.as_bytes(), &body.as_bytes())?
                .ok_or_else(unknown_reference)?;
            lua.create_string(result)
        })?;

    let registry = Rc::clone(references);
    let providers = resources.clone();
    let resolve = lua.create_function(move |lua, (resource, name): (LuaString, LuaString)| {
        let service = lua
            .app_data_ref::<crate::config::SharedStartupState>()
            .and_then(|state| crate::config::StartupState::read(&state).escrow.clone());
        if let Some(service) = service.filter(|s| s.runs_lua(&resource.to_string_lossy()))
            && registry
                .lookup_export(&resource.as_bytes(), &providers)
                .is_none_or(|target| {
                    !target
                        .runtime_exports
                        .raw_get::<Value>(name.to_string_lossy())
                        .is_ok_and(|value| !value.is_nil())
                })
        {
            let resource = resource.to_str()?.to_owned();
            let method = name.to_str()?.to_owned();
            let call = lua.create_function(move |lua, (_, args): (Value, MultiValue)| {
                let result = service
                    .export(&resource, &method, args.len(), messagepack::pack(args)?)
                    .map_err(Error::external)?;
                let (values, count) = messagepack::unpack_network(lua, &result)?;
                (1..=count)
                    .map(|i| values.raw_get::<Value>(i))
                    .collect::<mlua::Result<MultiValue>>()
            })?;
            return Ok((Some(call), None));
        }
        let Some(target) = registry.lookup_export(&resource.as_bytes(), &providers) else {
            return Ok((None, None));
        };
        let Some(target_lua) = target.lua.try_upgrade() else {
            return Ok((None, None));
        };
        let Some(callback) = target.export(&target_lua, &resource.as_bytes(), &name.as_bytes())?
        else {
            return Ok((None, None));
        };
        let id = target.add_reference(&target_lua, &callback, 1)?;
        let generation = target.generation;
        let reference = RetainedReference {
            runtime: target,
            id,
        };
        let registry = Rc::clone(&registry);
        let invoking = Rc::clone(&owner);
        let begin = lua.create_function(move |lua, (_, args): (Value, MultiValue)| {
            let _caller = stack_trace::enter_call(lua);
            let payload = messagepack::pack_for(lua, args)?;
            let result = registry.invoke(&invoking, &reference.runtime, reference.id, &payload)?;
            result.poll(
                lua,
                Some((name.to_string_lossy(), resource.to_string_lossy())),
            )
        })?;
        Ok((Some(wrapper.call::<Function>(begin)?), Some(generation)))
    })?;
    let registry = Rc::clone(references);
    let generation = lua.create_function(move |_, resource: LuaString| {
        Ok(registry
            .lookup_export(&resource.as_bytes(), &resources)
            .map(|runtime| runtime.generation))
    })?;
    let runtime_exports = runtime.runtime_exports.clone();
    let add = lua.create_function(move |_, (name, callback): (LuaString, Function)| {
        runtime_exports.raw_set(name, callback)
    })?;
    let exports: Table = crate::scripting::builtin::EXPORTS
        .load(lua)?
        .call((resolve, add, generation))?;
    globals.raw_set("exports", exports)?;
    references
        .runtimes
        .borrow_mut()
        .insert(Rc::from(name), runtime);
    Ok([
        ("GetFunctionReference", get_reference),
        ("CanonicalizeRef", canonicalize),
        ("InvokeFunctionReference", invoke_reference),
    ])
}
