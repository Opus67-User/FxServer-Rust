use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};
use tokio::sync::mpsc;

use super::{
    arguments::ScalarArgument,
    players::{Players, strict_player_id, wrap_query},
};
use crate::{
    hash::rage_hash,
    server::{PlayerRpcOperation, ServerEvent},
};

type BuildOperation = fn(i32, i32) -> PlayerRpcOperation;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    players: &Rc<Players>,
    send: Option<&mpsc::Sender<ServerEvent>>,
) -> mlua::Result<Vec<(i64, Function)>> {
    let resource = rage_hash(resource.bytes());
    let bindings: [(_, _, _, BuildOperation); 5] = [
        ("SetPlayerControl", 0xd17a_fcd8, 2, |enabled, flags| {
            PlayerRpcOperation::Control(enabled as u8, flags)
        }),
        ("SetPlayerInvincible", 0xdfb9_a2a2, 1, |enabled, _| {
            PlayerRpcOperation::Invincible(enabled as u8)
        }),
        ("SetPlayerModel", 0x774a_4c54, 1, |model, _| {
            PlayerRpcOperation::Model(model)
        }),
        ("SetPlayerWantedLevel", 0xb7a0_914b, 2, |level, delayed| {
            PlayerRpcOperation::WantedLevel(level, delayed as u8)
        }),
        ("ClearPlayerWantedLevel", 0x54ea_5bcc, 0, |_, _| {
            PlayerRpcOperation::ClearWantedLevel
        }),
    ];
    let mut raw = Vec::with_capacity(bindings.len());

    for (name, hash, length, operation) in bindings {
        let scalar = ScalarArgument::new(lua, hash)?;
        let send = send.cloned();
        let players = Rc::clone(players);
        let lookup =
            lua.create_function(move |_, (id, first, second): (LuaString, Value, Value)| {
                if let Some(target) = strict_player_id(&id.as_bytes(), hash)?
                    .and_then(|id| players.connected_snapshot(id))
                {
                    let first = if length > 0 { scalar.word(first)? } else { 0 };
                    let second = if length > 1 { scalar.word(second)? } else { 0 };
                    let operation = operation(first, second);
                    if let Some(send) = &send {
                        let _ = send.try_send(ServerEvent::PlayerRpc {
                            target,
                            resource,
                            operation,
                        });
                    }
                }
                Ok(false)
            })?;
        let invoke = wrap_query(lua, lookup, name, i64::from(hash))?;
        let named = if name == "SetPlayerModel" {
            lua.load(
                r#"
local invoke, globals = ...
local kind = type
return function(id, model)
    if kind(model) == "string" then model = globals.GetHashKey(model) end
    return invoke(id, model)
end
"#,
            )
            .set_name(name)
            .call((invoke.clone(), globals.clone()))?
        } else {
            invoke.clone()
        };
        globals.raw_set(name, named)?;
        raw.push((i64::from(hash), invoke));
    }
    Ok(raw)
}
