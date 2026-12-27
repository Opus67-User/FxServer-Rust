use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use mlua::{FromLuaMulti, Function, Lua, LuaString, MultiValue, Table, Value};

use super::super::references::{References, RetainedReference};
use serde_json::{Map, Value as Json};
use tokio::sync::mpsc;

use crate::{
    scripting::messagepack,
    server::{ConnectionNotice, ConnectionRequest, MAX_EVENT_PAYLOAD},
};

pub(super) struct Connection {
    pub(super) source: u32,
    card_callback: Option<CardCallback>,
    pending_card: Option<(String, Option<CardCallback>)>,
    notices: mpsc::Sender<ConnectionNotice>,
    finish: Option<mpsc::OwnedPermit<ConnectionNotice>>,
    dispatched: bool,
    kick_reason: String,
    resources: BTreeMap<Rc<str>, ResourceDeferral>,
    handover: Map<String, Json>,
}

type CardCallback = (Rc<str>, Rc<RetainedReference>);

#[derive(Default)]
struct ResourceDeferral {
    message: String,
    result: Option<Result<(), String>>,
}

impl Connection {
    pub(super) fn new(request: ConnectionRequest) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            source: request.source,
            card_callback: None,
            pending_card: None,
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
            if let Some((card, callback)) = self.pending_card.take() {
                self.present(card, callback);
            }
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
        self.card_callback = None;
        self.pending_card = None;
    }

    fn present(&mut self, card: String, callback: Option<CardCallback>) {
        if !self.active() {
            return;
        }
        if !self.dispatched {
            self.pending_card = Some((card, callback));
        } else if self
            .notices
            .try_send(ConnectionNotice::Frame(
                serde_json::json!({"defer": true, "deferVersion": 2, "card": card}),
            ))
            .is_ok()
            && callback.is_some()
        {
            self.card_callback = callback;
        }
    }

    pub(super) fn submission_callback(&self) -> Option<Rc<RetainedReference>> {
        self.card_callback
            .as_ref()
            .filter(|_| self.active())
            .map(|(_, callback)| Rc::clone(callback))
    }

    pub(super) fn remove_card_callback(&mut self, resource: &str) {
        if self
            .card_callback
            .as_ref()
            .is_some_and(|(owner, _)| owner.as_ref() == resource)
        {
            self.card_callback = None;
        }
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
            let _ = self.notices.try_send(ConnectionNotice::Frame(
                serde_json::json!({"defer": true, "deferVersion": 2, "message": pending}),
            ));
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
    references: &Rc<References>,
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
            let deferral = connection.resources.entry(Rc::clone(&owner)).or_default();
            if result.is_err() || !matches!(deferral.result, Some(Err(_))) {
                deferral.result = Some(result);
            }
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
    let owner = Rc::clone(resource);
    let registry = Rc::clone(references);
    let vm = lua.weak();
    deferrals.raw_set(
        "presentCard",
        callback(
            lua,
            connection,
            move |connection, (card, handler): (Value, Value)| {
                let card = if let Value::String(card) = card {
                    card.to_string_lossy()
                } else {
                    let payload = messagepack::pack(vec![card].into())?;
                    let (card,) = rmp_serde::from_slice::<(Json,)>(&payload)
                        .map_err(mlua::Error::external)?;
                    card.to_string()
                };
                if card.len() <= MAX_EVENT_PAYLOAD {
                    let handler = registry.retain_value(&vm.upgrade(), &handler)?;
                    connection.present(
                        card,
                        handler.map(|callback| (Rc::clone(&owner), Rc::new(callback))),
                    );
                }
                Ok(())
            },
        )?,
    )?;
    args.raw_set(3, deferrals)?;
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_done_preserves_rejection_with_another_resource_pending() -> mlua::Result<()> {
        for denied in [true, false] {
            let (notices, mut receiver) = mpsc::channel(4);
            let connection = Connection::new(ConnectionRequest {
                source: 65536,
                name: "Probe".into(),
                finish: notices.clone().try_reserve_owned().unwrap(),
                notices,
            });
            let hold_vm = Lua::new();
            let check_vm = Lua::new();
            let hold = arguments(
                &hold_vm,
                &Rc::from("hold"),
                "Probe",
                &connection,
                &Rc::default(),
            )?
            .get::<Table>(3)?;
            let check = arguments(
                &check_vm,
                &Rc::from("check"),
                "Probe",
                &connection,
                &Rc::default(),
            )?
            .get::<Table>(3)?;
            hold.get::<Function>("defer")?.call::<()>(())?;
            check.get::<Function>("defer")?.call::<()>(())?;
            let done = check.get::<Function>("done")?;
            if denied {
                done.call::<()>("denied")?;
            } else {
                done.call::<()>(())?;
            }
            done.call::<()>(())?;
            connection.borrow_mut().dispatched(true);
            if !denied {
                assert!(
                    matches!(receiver.try_recv(), Ok(ConnectionNotice::Frame(frame))
                    if frame["message"] == "hold: Deferring connection...\n")
                );
            }
            hold.get::<Function>("done")?.call::<()>(())?;
            let ConnectionNotice::Finished(result) = receiver.try_recv().unwrap() else {
                panic!("expected final admission decision");
            };
            if denied {
                assert_eq!(result.unwrap_err(), "denied");
            } else {
                assert!(result.unwrap().is_empty());
            }
            assert!(receiver.try_recv().is_err());
        }
        Ok(())
    }
}
