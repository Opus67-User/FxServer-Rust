use std::{cell::RefCell, rc::Rc};

use mlua::{Function, IntoLua, Lua, LuaString, Table, Value};

use super::arguments::{c_string, scalar_argument, string_argument};
use crate::server::{PlayerSnapshot, Sessions};

pub(super) const GUID_HASH: i64 = 0xe52d_9680;
pub(super) const ENDPOINT_HASH: i64 = 0xfee4_04f9;
pub(super) const PING_HASH: i64 = 0xff12_90d4;
pub(super) const LAST_MESSAGE_HASH: i64 = 0x427e_8e6a;
pub(super) const TIME_ONLINE_HASH: i64 = 0x67d2_e605;

pub(in crate::scripting) struct Players {
    sessions: Option<Sessions>,
    snapshot: RefCell<Vec<PlayerSnapshot>>,
}

impl Players {
    pub(in crate::scripting) fn new(sessions: Option<Sessions>) -> Self {
        Self {
            sessions,
            snapshot: RefCell::default(),
        }
    }
}

fn player_id(bytes: &[u8]) -> Option<u16> {
    let bytes = c_string(bytes);
    let first = bytes
        .iter()
        .position(|&byte| !matches!(byte, b' ' | b'\t'..=b'\r'))?;
    let bytes = &bytes[first..];
    let bytes = bytes.strip_prefix(b"+").unwrap_or(bytes);
    let mut digits = bytes.iter().take_while(|byte| byte.is_ascii_digit());
    digits.try_fold(0u16, |value, &byte| {
        value.checked_mul(10)?.checked_add(u16::from(byte - b'0'))
    })
}

pub(super) fn register(lua: &Lua, globals: &Table, players: &Rc<Players>) -> mlua::Result<()> {
    let roster = Rc::clone(players);
    globals.raw_set(
        "GetNumPlayerIndices",
        lua.create_function(move |_, ()| {
            let snapshot = roster
                .sessions
                .as_ref()
                .map_or_else(Vec::new, Sessions::player_snapshot);
            let count = snapshot.len();
            roster.snapshot.replace(snapshot);
            Ok(count)
        })?,
    )?;

    let roster = Rc::clone(players);
    let index_slot = scalar_argument(lua, 0xc8a9_ce08)?;
    globals.raw_set(
        "GetPlayerFromIndex",
        lua.create_function(move |_, index: Value| {
            let index = index_slot.call::<i32>(index)?;
            Ok(roster
                .snapshot
                .borrow()
                .get(index as usize)
                .and_then(PlayerSnapshot::id)
                .map(|id| id.to_string()))
        })?,
    )?;

    let roster = Rc::clone(players);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "DoesPlayerExist",
        lua.create_function(move |_, id: Value| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            let exists = text
                .as_ref()
                .and_then(|text| player_id(&text.as_bytes()))
                .is_some_and(|id| {
                    roster
                        .sessions
                        .as_ref()
                        .is_some_and(|sessions| sessions.has_player(id))
                });
            Ok(if exists {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let roster = Rc::clone(players);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "GetPlayerName",
        lua.create_function(move |_, id: Value| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            Ok(text
                .as_ref()
                .and_then(|text| player_id(&text.as_bytes()))
                .and_then(|id| roster.sessions.as_ref()?.player_name(id)))
        })?,
    )?;

    register_query(
        lua,
        globals,
        players,
        "GetPlayerGuid",
        GUID_HASH,
        |sessions, id| sessions?.player_guid(id),
    )?;
    register_query(
        lua,
        globals,
        players,
        "GetPlayerEndpoint",
        ENDPOINT_HASH,
        |sessions, id| sessions?.player_endpoint(id),
    )?;
    for (name, hash, query, missing) in [
        (
            "GetPlayerPing",
            PING_HASH,
            Sessions::player_ping as fn(&Sessions, u16) -> Option<i32>,
            0,
        ),
        (
            "GetPlayerLastMsg",
            LAST_MESSAGE_HASH,
            Sessions::player_last_message,
            i32::MAX,
        ),
        (
            "GetPlayerTimeOnline",
            TIME_ONLINE_HASH,
            Sessions::player_time_online,
            0,
        ),
    ] {
        register_query(lua, globals, players, name, hash, move |sessions, id| {
            sessions
                .and_then(|sessions| query(sessions, id))
                .unwrap_or(missing)
        })?;
    }
    Ok(())
}

fn register_query<R: IntoLua>(
    lua: &Lua,
    globals: &Table,
    players: &Rc<Players>,
    name: &str,
    hash: i64,
    query: impl Fn(Option<&Sessions>, u16) -> R + 'static,
) -> mlua::Result<()> {
    let roster = Rc::clone(players);
    let lookup = lua.create_function(move |_, id: LuaString| {
        let id = player_id(&id.as_bytes()).unwrap_or_default();
        Ok(query(roster.sessions.as_ref(), id))
    })?;
    let wrapped = lua
        .load(
            r#"
local lookup, native_string, null_id = ...
local fail = error
return function(id)
    id = native_string(id)
    if id == nil then fail(null_id, 0) end
    return lookup(id)
end
"#,
        )
        .set_name(name)
        .call::<Function>((
            lookup,
            string_argument(lua)?,
            format!("native {hash:016x}: Argument at index 0 was null."),
        ))?;
    globals.raw_set(name, wrapped)
}
