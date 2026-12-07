use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use mlua::{Error, Function, MultiValue, Value};

use crate::{scripting::messagepack, server::ScriptWorld};

use super::super::references::References;

const MAX_HANDLERS: usize = 4096;
const MAX_NESTING: usize = 32;

struct Handler {
    resource: Rc<str>,
    bag: Vec<u8>,
    key: Vec<u8>,
    callback: Function,
}

pub(in crate::scripting) struct StateBags {
    pub(super) world: ScriptWorld,
    references: Rc<References>,
    next_cookie: Cell<i32>,
    handlers: RefCell<BTreeMap<i32, Handler>>,
    depth: Cell<usize>,
}

impl StateBags {
    pub(in crate::scripting) fn new(world: ScriptWorld, references: Rc<References>) -> Self {
        Self {
            world,
            references,
            next_cookie: Cell::new(0),
            handlers: RefCell::default(),
            depth: Cell::default(),
        }
    }

    pub(super) fn add(
        &self,
        resource: Rc<str>,
        bag: Vec<u8>,
        key: Vec<u8>,
        reference: &[u8],
    ) -> mlua::Result<i32> {
        let Some(reference) = self.references.retain(reference)? else {
            return Err(Error::runtime("invalid state bag change handler reference"));
        };
        let Some((_, callback)) = reference.resolve()? else {
            return Err(Error::runtime("invalid state bag change handler reference"));
        };
        let mut handlers = self.handlers.borrow_mut();
        if handlers.len() >= MAX_HANDLERS {
            return Err(Error::runtime("state bag change handler limit exceeded"));
        }
        let cookie = self
            .next_cookie
            .get()
            .checked_add(1)
            .ok_or_else(|| Error::runtime("state bag change handler cookies exhausted"))?;
        handlers.insert(
            cookie,
            Handler {
                resource,
                bag,
                key,
                callback,
            },
        );
        self.next_cookie.set(cookie);
        Ok(cookie)
    }

    pub(super) fn remove(&self, cookie: i32) {
        self.handlers.borrow_mut().remove(&cookie);
    }

    pub(in crate::scripting) fn unregister(&self, resource: &str) {
        self.handlers
            .borrow_mut()
            .retain(|_, handler| handler.resource.as_ref() != resource);
    }

    pub(super) fn write(
        &self,
        bag: &[u8],
        key: &[u8],
        data: &[u8],
        replicated: bool,
    ) -> mlua::Result<bool> {
        if !self.world.can_set_state_bag(bag, key, data) {
            return Ok(false);
        }
        let depth = self.depth.get();
        if depth >= MAX_NESTING {
            return Err(Error::runtime("state bag handler nesting limit exceeded"));
        }
        self.depth.set(depth + 1);
        let matching: Vec<i32> = self
            .handlers
            .borrow()
            .iter()
            .filter(|(_, handler)| {
                (handler.bag.is_empty() || handler.bag == bag)
                    && (handler.key.is_empty() || handler.key == key)
            })
            .map(|(&cookie, _)| cookie)
            .collect();
        for cookie in matching {
            let callback = self
                .handlers
                .borrow()
                .get(&cookie)
                .map(|h| h.callback.clone());
            if let Some(callback) = callback {
                self.notify(callback, bag, key, data, replicated);
            }
        }
        self.depth.set(depth);
        Ok(self.world.set_state_bag(bag, key, data, replicated))
    }

    fn notify(&self, callback: Function, bag: &[u8], key: &[u8], data: &[u8], replicated: bool) {
        let Some(lua) = callback.weak_lua().try_upgrade() else {
            return;
        };
        let report = |result: mlua::Result<MultiValue>| {
            if let Err(error) = result {
                eprintln!("State bag change handler failed: {error:#}");
            }
        };
        let result = (|| {
            let args = MultiValue::from_vec(vec![
                Value::String(lua.create_string(bag)?),
                Value::String(lua.create_string(key)?),
                messagepack::unpack_state(&lua, data)?,
                Value::Integer(0),
                Value::Boolean(replicated),
            ]);
            self.references
                .start_callback(&lua, None, callback, args, report)
        })();
        match result {
            Ok(Some(result)) => report(result),
            Ok(None) => {}
            Err(error) => report(Err(error)),
        }
    }
}
