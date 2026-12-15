use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    references::{References, RetainedReference},
};
pub(super) const ADD_HASH: i64 = 0xab7f_7241;
const MAX_NOTIFICATION_DEPTH: usize = 32;

#[derive(Default)]
pub(in crate::scripting) struct Listeners {
    next_cookie: Cell<i32>,
    notification_depth: Cell<usize>,
    entries: RefCell<BTreeMap<i32, Rc<Listener>>>,
}

struct Listener {
    owner: Rc<str>,
    pattern: Option<LuaString>,
    callback: Option<RetainedReference>,
}

impl Listeners {
    fn insert(
        &self,
        owner: Rc<str>,
        pattern: Option<LuaString>,
        callback: Option<RetainedReference>,
    ) -> mlua::Result<i32> {
        let cookie = self
            .next_cookie
            .get()
            .checked_add(1)
            .ok_or_else(|| Error::runtime("convar listener limit reached"))?;
        self.entries.borrow_mut().insert(
            cookie,
            Rc::new(Listener {
                owner,
                pattern,
                callback,
            }),
        );
        self.next_cookie.set(cookie);
        Ok(cookie)
    }

    pub(in crate::scripting) fn remove_resource(&self, resource: &str) {
        self.entries
            .borrow_mut()
            .retain(|_, entry| entry.owner.as_ref() != resource);
    }

    pub(in crate::scripting) fn notify(
        &self,
        references: &Rc<References>,
        caller: Option<&str>,
        name: &[u8],
    ) {
        let depth = self.notification_depth.get();
        if depth >= MAX_NOTIFICATION_DEPTH {
            return;
        }
        self.notification_depth.set(depth + 1);
        let cookies: Vec<_> = self
            .entries
            .borrow()
            .iter()
            .filter(|(_, entry)| matches_pattern(entry.pattern.as_ref(), name))
            .map(|(&cookie, _)| cookie)
            .collect();
        for cookie in cookies {
            let entry = self.entries.borrow().get(&cookie).cloned();
            let Some(reference) = entry.as_ref().and_then(|entry| entry.callback.as_ref()) else {
                continue;
            };
            let report = |result: mlua::Result<MultiValue>| {
                if let Err(error) = result {
                    eprintln!("Convar listener failed: {error:#}");
                }
            };
            let result = (|| {
                let Some((lua, callback)) = reference.resolve()? else {
                    return Ok(None);
                };
                let args = MultiValue::from_vec(vec![
                    Value::String(lua.create_string(name)?),
                    Value::String(lua.create_string(b"")?),
                ]);
                references.start_callback(&lua, caller.map(Rc::from), callback, args, report)
            })();
            match result {
                Ok(Some(result)) => report(result),
                Ok(None) => {}
                Err(error) => report(Err(error)),
            }
        }
        self.notification_depth.set(depth);
    }
}

fn matches_pattern(pattern: Option<&LuaString>, name: &[u8]) -> bool {
    pattern.map_or_else(
        || !name.iter().any(|byte| matches!(byte, b'\r' | b'\n')),
        |pattern| {
            c_string(&pattern.as_bytes())
                .split(|byte| matches!(byte, b' ' | b'+'))
                .any(|alternative| matches_alternative(alternative, name))
        },
    )
}

pub(in crate::scripting) fn matches_alternative(mut pattern: &[u8], mut name: &[u8]) -> bool {
    let mut wildcard = None;
    while let Some((&byte, rest)) = name.split_first() {
        match pattern.split_first() {
            Some((b'*', suffix)) => {
                wildcard = Some((suffix, name));
                pattern = suffix;
            }
            Some((&literal, suffix)) if literal.eq_ignore_ascii_case(&byte) => {
                pattern = suffix;
                name = rest;
            }
            _ => match wildcard {
                Some((suffix, [byte, rest @ ..])) if !matches!(byte, b'\r' | b'\n') => {
                    wildcard = Some((suffix, rest));
                    pattern = suffix;
                    name = rest;
                }
                _ => return false,
            },
        }
    }
    pattern.iter().all(|byte| *byte == b'*')
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    get_reference: Function,
    listeners: &Rc<Listeners>,
    references: &Rc<References>,
) -> mlua::Result<Function> {
    let entries = Rc::clone(listeners);
    let registry = Rc::clone(references);
    let owner: Rc<str> = Rc::from(resource);
    let add = lua.create_function(
        move |_, (pattern, reference): (Option<LuaString>, LuaString)| {
            let callback = registry.retain(&reference.as_bytes())?;
            entries.insert(Rc::clone(&owner), pattern, callback)
        },
    )?;
    let entries = Rc::clone(listeners);
    let remove = lua.create_function(move |_, cookie: i32| {
        let listener = entries.entries.borrow_mut().remove(&cookie);
        drop(listener);
        Ok(false)
    })?;
    let (add_named, add_raw, remove) = lua
        .load(
            r#"
local add, remove, get_reference, native_string, native_int = ...
local fail = error

local function add_raw(pattern, reference)
    if reference == nil then
        fail("native 00000000ab7f7241: Argument at index 1 was null.", 0)
    end
    return add(pattern, reference)
end

return function(pattern, callback)
    return add_raw(native_string(pattern), get_reference(callback))
end, add_raw, function(cookie)
    return remove(native_int(cookie))
end
"#,
        )
        .set_name("Convar listener natives")
        .call::<(Function, Function, Function)>((
            add,
            remove,
            get_reference,
            string_argument(lua)?,
            scalar_argument(lua, 0xeac4_9841)?,
        ))?;

    globals.raw_set("AddConvarChangeListener", add_named)?;
    globals.raw_set("RemoveConvarChangeListener", remove)?;
    Ok(add_raw)
}
