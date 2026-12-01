use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    event_payload,
};
use crate::scripting::InstructionBudget;

const TRIGGER: u32 = 0x9131_0870;
const REGISTER: u32 = 0xd233_a168;
const VOID_RESULT_SENTINEL: i64 = 0x7fed_cafe;
const MAX_DISPATCH_DEPTH: usize = 32;

#[derive(Clone)]
struct Route {
    resource: Rc<str>,
    handler: Function,
}

struct Receiver {
    deliver: Function,
    subscriptions: Table,
}

#[derive(Default)]
pub(in crate::scripting) struct Events {
    routes: RefCell<HashMap<Vec<u8>, Vec<Route>>>,
    frames: RefCell<Vec<bool>>,
    last_canceled: Cell<bool>,
}

impl Events {
    fn register(&self, lua: &Lua, resource: &Rc<str>, event: &[u8]) -> mlua::Result<()> {
        let receiver = lua
            .app_data_ref::<Receiver>()
            .expect("event receiver registered");
        let name = lua.create_string(event)?;
        if receiver
            .subscriptions
            .raw_get::<Option<bool>>(&name)?
            .is_some()
        {
            return Ok(());
        }
        receiver.subscriptions.raw_set(name, true)?;
        self.routes
            .borrow_mut()
            .entry(event.to_vec())
            .or_default()
            .push(Route {
                resource: Rc::clone(resource),
                handler: receiver.deliver.clone(),
            });
        Ok(())
    }

    fn cancel(&self) {
        if let Some(frame) = self.frames.borrow_mut().last_mut() {
            *frame = true;
        }
    }

    fn trigger(&self, event: &[u8], payload: &[u8]) -> mlua::Result<Value> {
        {
            let mut frames = self.frames.borrow_mut();
            if frames.len() >= MAX_DISPATCH_DEPTH {
                return Err(Error::runtime("local event nesting limit exceeded"));
            }
            frames.push(false);
        }
        if !event.starts_with(b"__cfx_nui:") {
            let deliveries = {
                let routes = self.routes.borrow();
                [b"*".as_slice(), event]
                    .into_iter()
                    .filter_map(|name| routes.get(name))
                    .flat_map(|entries| entries.iter().rev().cloned())
                    .collect::<Vec<_>>()
            };
            for entry in deliveries {
                if let Err(error) = entry.deliver(event, payload) {
                    eprintln!(
                        "resource {:?} could not deliver a local event: {error:#}",
                        entry.resource
                    );
                }
            }
        }
        let canceled = self.frames.borrow_mut().pop().expect("active local event");
        self.last_canceled.set(canceled);
        Ok(if canceled {
            Value::Boolean(false)
        } else {
            Value::Integer(VOID_RESULT_SENTINEL)
        })
    }
}

impl Route {
    fn deliver(&self, event: &[u8], payload: &[u8]) -> mlua::Result<()> {
        let Some(lua) = self.handler.weak_lua().try_upgrade() else {
            return Ok(());
        };
        let globals = lua.globals();
        let name = lua.create_string(event)?;
        let args = event_payload::unpack(&lua, payload)?;
        let previous = globals.raw_get::<Value>("source")?;
        globals.raw_set("source", "")?;
        let result = self.handler.call::<()>((name, args));
        let restore = globals.raw_set("source", previous);
        result.and(restore)
    }
}

fn text(convert: &Function, value: Value, native: u32, index: usize) -> mlua::Result<LuaString> {
    convert.call::<Option<LuaString>>(value)?.ok_or_else(|| {
        Error::runtime(format!(
            "native {native:016x}: Argument at index {index} was null."
        ))
    })
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    events: &Rc<Events>,
) -> mlua::Result<()> {
    let bus = Rc::clone(events);
    globals.raw_set(
        "CancelEvent",
        lua.create_function(move |_, ()| {
            bus.cancel();
            Ok(false)
        })?,
    )?;

    let bus = Rc::clone(events);
    globals.raw_set(
        "WasEventCanceled",
        lua.create_function(move |_, ()| {
            Ok(if bus.last_canceled.get() {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let resource: Rc<str> = Rc::from(resource);
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let owner = Rc::clone(&resource);
    let register_event = lua.create_function(move |lua, name: Value| {
        let name = text(&stringify, name, REGISTER, 0)?;
        bus.register(lua, &owner, c_string(&name.as_bytes()))?;
        Ok(false)
    })?;
    globals.raw_set("RegisterResourceAsEventHandler", &register_event)?;

    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let length_slot = scalar_argument(lua, TRIGGER)?;
    globals.raw_set(
        "TriggerEventInternal",
        lua.create_function(move |_, (event, payload, length): (Value, Value, Value)| {
            let event = text(&stringify, event, TRIGGER, 0)?;
            let payload = text(&stringify, payload, TRIGGER, 1)?;
            let length = length_slot.call::<i32>(length)? as u32 as usize;
            let bytes = payload.as_bytes();
            let data = bytes
                .get(..length)
                .filter(|data| data.len() <= event_payload::MAX_BYTES)
                .ok_or_else(|| {
                    Error::runtime("local event payload length exceeds its input or limit")
                })?;
            bus.trigger(c_string(&event.as_bytes()), data)
        })?,
    )?;

    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "TriggerEvent",
        lua.create_function(move |_, (event, args): (Value, MultiValue)| {
            let payload = event_payload::pack(args)?;
            let event = text(&stringify, event, TRIGGER, 0)?;
            bus.trigger(c_string(&event.as_bytes()), &payload)
        })?,
    )?;

    let run_handler = lua.create_function(move |lua, handler: Function| {
        if lua
            .app_data_ref::<InstructionBudget>()
            .is_some_and(|budget| budget.0.get() != 0)
            && let Err(error) = handler.call::<()>(())
        {
            eprintln!("resource {resource:?} local event handler failed: {error:#}");
        }
        Ok(())
    })?;
    let (add, remove, deliver): (Function, Function, Function) = lua
        .load(include_str!("events.lua"))
        .set_name("Local event handlers")
        .call((run_handler, register_event))?;
    globals.raw_set("AddEventHandler", add)?;
    globals.raw_set("RemoveEventHandler", remove)?;
    lua.set_app_data(Receiver {
        deliver,
        subscriptions: lua.create_table()?,
    });
    Ok(())
}
