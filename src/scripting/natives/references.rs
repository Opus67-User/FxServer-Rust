use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value, WeakLua};

use super::arguments::{c_string, string_argument};
use crate::scripting::{InstructionBudget, messagepack};

const MAX_CALL_DEPTH: usize = 32;
const PACKED_NIL: u8 = 0xc0;

struct Runtime {
    lua: WeakLua,
    name: Rc<str>,
    instance: i32,
    runtime_exports: Table,
    manifest_exports: HashSet<Vec<u8>>,
    callbacks: Table,
    next_ref: Cell<i32>,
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
        self.callbacks
            .raw_get::<Option<Table>>(id)?
            .map(|entry| entry.raw_get(1))
            .transpose()
    }

    fn export(&self, lua: &Lua, name: &[u8]) -> mlua::Result<Option<Function>> {
        let key = lua.create_string(name)?;
        let registered = self.runtime_exports.raw_get::<Option<Function>>(&key)?;
        if registered.is_some() || !self.manifest_exports.contains(name) {
            return Ok(registered);
        }
        Ok(match lua.globals().raw_get::<Value>(key)? {
            Value::Function(callback) => Some(callback),
            _ => None,
        })
    }
}

#[derive(Default)]
pub(in crate::scripting) struct References {
    runtimes: RefCell<HashMap<Rc<str>, Rc<Runtime>>>,
    callers: RefCell<Vec<Rc<str>>>,
}

pub(super) struct RetainedReference {
    runtime: Rc<Runtime>,
    id: i32,
}

impl Drop for RetainedReference {
    fn drop(&mut self) {
        let _ = self.runtime.delete(self.id);
    }
}

impl References {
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

    pub(super) fn invoke_retained(
        &self,
        caller: &Rc<str>,
        callback: &RetainedReference,
        payload: &[u8],
    ) -> mlua::Result<()> {
        self.invoke(caller, &callback.runtime, callback.id, payload)?;
        Ok(())
    }

    fn lookup(&self, reference: &[u8]) -> Option<(Rc<Runtime>, i32)> {
        let reference = std::str::from_utf8(c_string(reference)).ok()?;
        let mut fields = reference.splitn(3, ':');
        let name = fields.next()?;
        let instance = fields.next()?.parse::<i32>().ok()?;
        let id = fields.next()?.parse::<i32>().ok()?;
        let runtime = self.runtimes.borrow().get(name)?.clone();
        (runtime.instance == instance && runtime.lua.try_upgrade().is_some())
            .then_some((runtime, id))
    }

    fn invoke(
        &self,
        caller: &Rc<str>,
        runtime: &Runtime,
        id: i32,
        payload: &[u8],
    ) -> mlua::Result<Vec<u8>> {
        let lua = runtime.lua.try_upgrade().ok_or_else(unknown_reference)?;
        let Some(callback) = runtime.callback(id)? else {
            eprintln!(
                "resource {:?}: Invalid ref call attempt: {id}",
                runtime.name
            );
            return Ok(vec![PACKED_NIL]);
        };
        if payload.len() > messagepack::MAX_BYTES {
            return Err(Error::runtime(
                "function reference payload exceeds the script limit",
            ));
        }
        if self.callers.borrow().len() >= MAX_CALL_DEPTH {
            return Err(Error::runtime("function reference nesting limit exceeded"));
        }
        if lua
            .app_data_ref::<InstructionBudget>()
            .is_some_and(|budget| budget.0.get() == 0)
        {
            return Err(Error::runtime("Lua instruction budget exceeded"));
        }
        let args = messagepack::unpack_values(&lua, payload)?;
        self.callers.borrow_mut().push(Rc::clone(caller));
        let result = callback.call::<MultiValue>(args);
        self.callers.borrow_mut().pop();
        match result {
            Ok(values) => messagepack::pack_results(&lua, values),
            Err(error) => {
                eprintln!(
                    "resource {:?} function reference failed: {error:#}",
                    runtime.name
                );
                Ok(vec![PACKED_NIL])
            }
        }
    }

    fn lookup_export(&self, owner: &[u8]) -> Option<Rc<Runtime>> {
        let owner = std::str::from_utf8(owner).ok()?;
        let owner = if owner == "txAdmin" { "monitor" } else { owner };
        self.runtimes.borrow().get(owner).cloned()
    }
}

fn unknown_reference() -> Error {
    Error::runtime("Execution of function reference in script host failed: ")
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    name: &str,
    manifest_exports: &[Vec<u8>],
    references: &Rc<References>,
) -> mlua::Result<[(&'static str, Function); 3]> {
    let owner: Rc<str> = Rc::from(name);
    let runtime = Rc::new(Runtime {
        lua: lua.weak(),
        name: Rc::clone(&owner),
        instance: globals.raw_get::<Function>("GetInstanceId")?.call(())?,
        runtime_exports: lua.create_table()?,
        manifest_exports: manifest_exports.iter().cloned().collect(),
        callbacks: lua.create_table()?,
        next_ref: Cell::new(0),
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
            if let Some((target, id)) = reference
                .as_ref()
                .and_then(|reference| registry.lookup(&reference.as_bytes()))
            {
                target.delete(id)?;
            }
            Ok(false)
        })?,
    )?;

    let current = Rc::clone(&runtime);
    let get_reference = lua.create_function(move |lua, callback: Value| {
        let Value::Function(callback) = callback else {
            return Ok(None);
        };
        let id = current.add_reference(lua, &callback, 0)?;
        Ok(Some(current.identity(id)))
    })?;
    let current = Rc::clone(&runtime);
    let canonicalize = lua.create_function(move |_, id: i32| Ok(current.identity(id)))?;

    let registry = Rc::clone(references);
    let invoking = Rc::clone(&owner);
    let invoke_reference =
        lua.create_function(move |lua, (reference, body): (LuaString, LuaString)| {
            let (target, id) = registry
                .lookup(&reference.as_bytes())
                .ok_or_else(unknown_reference)?;
            let values = registry.invoke(&invoking, &target, id, &body.as_bytes())?;
            lua.create_string(values)
        })?;

    let registry = Rc::clone(references);
    let resolve = lua.create_function(move |lua, (resource, name): (LuaString, LuaString)| {
        let Some(target) = registry.lookup_export(&resource.as_bytes()) else { return Ok(None) };
        let Some(target_lua) = target.lua.try_upgrade() else { return Ok(None) };
        let Some(callback) = target.export(&target_lua, &name.as_bytes())? else { return Ok(None) };
        let id = target.add_reference(&target_lua, &callback, 1)?;
        let registry = Rc::clone(&registry);
        let invoking = Rc::clone(&owner);
        lua.create_function(move |lua, (_, args): (Value, MultiValue)| {
            let payload = messagepack::pack(args)?;
            let values = registry.invoke(&invoking, &target, id, &payload)?;
            if values == [PACKED_NIL] {
                return Err(Error::runtime(format!(
                    "\n^5 An error occurred while calling export `{}` in resource `{}`:\n  nil\n^5 ---",
                    name.to_string_lossy(), resource.to_string_lossy()
                )));
            }
            messagepack::unpack_values(lua, &values)
        }).map(Some)
    })?;
    let runtime_exports = runtime.runtime_exports.clone();
    let add = lua.create_function(move |_, (name, callback): (LuaString, Function)| {
        runtime_exports.raw_set(name, callback)
    })?;
    let exports: Table = lua
        .load(include_str!("exports.lua"))
        .set_name("Resource exports")
        .call((resolve, add))?;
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
