use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use mlua::{FromLuaMulti, Function, Lua, LuaString, MultiValue, Table, Value};
use serde_json::{Map, Value as Json};
use tokio::sync::mpsc;

use crate::{
    scripting::messagepack,
    server::{ConnectionNotice, ConnectionRequest, MAX_EVENT_PAYLOAD},
};

pub(super) struct Connection {
    notices: mpsc::Sender<ConnectionNotice>,
    finish: Option<mpsc::OwnedPermit<ConnectionNotice>>,
    dispatched: bool,
    kick_reason: String,
    resources: BTreeMap<Rc<str>, ResourceDeferral>,
    handover: Map<String, Json>,
}

#[derive(Default)]
struct ResourceDeferral {
    message: String,
    result: Option<Result<(), String>>,
}

impl Connection {
    pub(super) fn new(request: ConnectionRequest) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            notices: request.notices,
            finish: Some(request.finish),
            dispatched: false,
            kick_reason: "Resource prevented connection.".into(),
            resources: BTreeMap::new(),
            handover: Map::new(),
        }))
    }

    pub(super) fn active(&self) -> bool {
        self.finish.is_some() && !self.notices.is_closed()
    }

    pub(super) fn dispatched(&mut self, allowed: bool) {
        self.dispatched = true;
        if allowed {
            self.publish();
        } else {
            let reason = std::mem::take(&mut self.kick_reason);
            self.complete(Err(reason));
        }
    }

    fn complete(&mut self, result: Result<Map<String, Json>, String>) {
        if let Some(finish) = self.finish.take() {
            finish.send(ConnectionNotice::Finished(result));
        }
        self.resources.clear();
        self.handover.clear();
    }

    fn publish(&mut self) {
        if !self.dispatched || !self.active() {
            return;
        }
        let mut pending = String::new();
        for (resource, deferral) in &self.resources {
            match &deferral.result {
                Some(Ok(())) => {}
                Some(Err(message)) => {
                    let failure = message.clone();
                    self.complete(Err(failure));
                    return;
                }
                None => {
                    pending.push_str(resource);
                    pending.push_str(": ");
                    pending.push_str(&deferral.message);
                    pending.push('\n');
                }
            }
        }
        if pending.is_empty() {
            let handover = std::mem::take(&mut self.handover);
            self.complete(Ok(handover));
        } else {
            let _ = self.notices.try_send(ConnectionNotice::Progress(pending));
        }
    }
}

fn callback<A: FromLuaMulti>(
    lua: &Lua,
    connection: &Rc<RefCell<Connection>>,
    run: impl Fn(&mut Connection, A) -> mlua::Result<()> + 'static,
) -> mlua::Result<Function> {
    let connection = Rc::downgrade(connection);
    lua.create_function(move |_, args: A| {
        if let Some(connection) = connection.upgrade() {
            let mut connection = connection.borrow_mut();
            if connection.active() {
                return run(&mut connection, args);
            }
        }
        Ok(())
    })
}

pub(super) fn arguments(
    lua: &Lua,
    resource: &Rc<str>,
    name: &str,
    connection: &Rc<RefCell<Connection>>,
) -> mlua::Result<Table> {
    let args = lua.create_table_with_capacity(3, 0)?;
    args.raw_set(1, name)?;
    args.raw_set(
        2,
        callback(lua, connection, |connection, reason: LuaString| {
            connection.kick_reason = reason.to_string_lossy();
            Ok(())
        })?,
    )?;
    let deferrals = lua.create_table_with_capacity(0, 4)?;
    let owner = Rc::clone(resource);
    deferrals.raw_set(
        "defer",
        callback(lua, connection, move |connection, ()| {
            connection.resources.insert(
                Rc::clone(&owner),
                ResourceDeferral {
                    message: "Deferring connection...".into(),
                    result: None,
                },
            );
            connection.publish();
            Ok(())
        })?,
    )?;
    let owner = Rc::clone(resource);
    deferrals.raw_set(
        "update",
        callback(lua, connection, move |connection, message: LuaString| {
            connection
                .resources
                .entry(Rc::clone(&owner))
                .or_default()
                .message = message.to_string_lossy();
            connection.publish();
            Ok(())
        })?,
    )?;
    let owner = Rc::clone(resource);
    deferrals.raw_set(
        "done",
        callback(lua, connection, move |connection, args: MultiValue| {
            let result = if args.len() == 1 {
                Err(match &args[0] {
                    Value::String(reason) => reason.to_string_lossy(),
                    _ => "Unknown error".into(),
                })
            } else {
                Ok(())
            };
            connection
                .resources
                .entry(Rc::clone(&owner))
                .or_default()
                .result = Some(result);
            connection.publish();
            Ok(())
        })?,
    )?;
    deferrals.raw_set(
        "handover",
        callback(lua, connection, |connection, value: Value| {
            let offered = messagepack::pack(vec![value].into())?;
            if offered.len() <= MAX_EVENT_PAYLOAD
                && let Ok((values,)) = rmp_serde::from_slice::<(Map<String, Json>,)>(&offered)
            {
                let mut handover = connection.handover.clone();
                handover.extend(values);
                if serde_json::to_vec(&handover).is_ok_and(|bytes| bytes.len() <= MAX_EVENT_PAYLOAD)
                {
                    connection.handover = handover;
                }
            }
            Ok(())
        })?,
    )?;
    args.raw_set(3, deferrals)?;
    Ok(args)
}
