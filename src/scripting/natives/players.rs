use std::{cell::RefCell, rc::Rc};

use mlua::{Function, IntoLua, Lua, LuaString, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    vectors::Vector,
};
use crate::server::{PlayerModifiers, PlayerProtection, PlayerSnapshot, ScriptWorld, Sessions};

pub(super) const CAMERA_ROTATION_HASH: i64 = 0x433c_765d;
pub(super) const FOCUS_POSITION_HASH: i64 = 0x586f_80ff;
pub(super) const VOICE_PROXIMITY_HASH: i64 = 0xffee_f513;
pub(super) const INVINCIBLE_HASH: i64 = 0x680c_90ee;
pub(super) const MAX_ARMOUR_HASH: i64 = 0x02a5_0657;
pub(super) const MAX_HEALTH_HASH: i64 = 0x8154_e470;
pub(super) const TEAM_HASH: i64 = 0x9873_e404;
pub(super) const AIR_DRAG_HASH: i64 = 0x62fc_38d0;
pub(super) const MELEE_DAMAGE_HASH: i64 = 0x8689_a825;
pub(super) const WEAPON_DAMAGE_HASH: i64 = 0x2a3d_7cda;
pub(super) const WEAPON_DEFENSE_HASH: i64 = 0xf154_3251;
pub(super) const WEAPON_DEFENSE_SECONDARY_HASH: i64 = 0x986b_65ff;
pub(super) const SUPER_JUMP_HASH: i64 = 0xc7d2_c20c;
pub(super) const FREE_CAMERA_HASH: i64 = 0x1f14_f2ac;
pub(super) const GUID_HASH: i64 = 0xe52d_9680;
pub(super) const ENDPOINT_HASH: i64 = 0xfee4_04f9;
pub(super) const PING_HASH: i64 = 0xff12_90d4;
pub(super) const LAST_MESSAGE_HASH: i64 = 0x427e_8e6a;
pub(super) const TIME_ONLINE_HASH: i64 = 0x67d2_e605;
pub(super) const NUM_IDENTIFIERS_HASH: i64 = 0xff7f_66ab;
pub(super) const IDENTIFIER_HASH: i64 = 0x7302_dbcf;
pub(super) const IDENTIFIER_BY_TYPE_HASH: i64 = 0xa61c_8fc6;
pub(super) const PLAYER_FROM_BAG_HASH: i64 = 0xa561_35e0;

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

    fn ip_identifier(&self, id: &LuaString) -> Option<String> {
        self.sessions
            .as_ref()?
            .player_ip_identifier(script_player_id(&id.as_bytes())?)
    }
}

pub(super) fn player_id(bytes: &[u8]) -> Option<u16> {
    u16::try_from(script_player_id(bytes)?).ok()
}

fn script_player_id(bytes: &[u8]) -> Option<u32> {
    let bytes = c_string(bytes);
    let first = bytes
        .iter()
        .position(|&byte| !matches!(byte, b' ' | b'\t'..=b'\r'))?;
    let bytes = &bytes[first..];
    let bytes = bytes.strip_prefix(b"+").unwrap_or(bytes);
    let mut digits = bytes.iter().take_while(|byte| byte.is_ascii_digit());
    digits.try_fold(0u32, |value, &byte| {
        value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))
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
                .and_then(|text| script_player_id(&text.as_bytes()))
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
                .and_then(|sessions| query(sessions, u16::try_from(id).ok()?))
                .unwrap_or(missing)
        })?;
    }
    register_identifiers(lua, globals, players)?;
    register_voice(lua, globals, players.sessions.as_ref())?;

    let roster = Rc::clone(players);
    let lookup = lua.create_function(move |_, bag: LuaString| {
        let player = bag
            .as_bytes()
            .strip_prefix(b"player:")
            .and_then(player_id)
            .filter(|&id| {
                roster
                    .sessions
                    .as_ref()
                    .is_some_and(|sessions| sessions.has_player(id))
            });
        Ok(player.unwrap_or_default())
    })?;
    let name = "GetPlayerFromStateBagName";
    globals.raw_set(name, wrap_query(lua, lookup, name, PLAYER_FROM_BAG_HASH)?)
}

pub(super) fn register_sync(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    for (name, hash, query) in [
        (
            "GetPlayerCameraRotation",
            CAMERA_ROTATION_HASH,
            ScriptWorld::player_camera_rotation as fn(&ScriptWorld, u16) -> Option<[f32; 3]>,
        ),
        (
            "GetPlayerFocusPos",
            FOCUS_POSITION_HASH,
            ScriptWorld::player_focus_position,
        ),
        (
            "NetworkGetVoiceProximityOverrideForPlayer",
            VOICE_PROXIMITY_HASH,
            ScriptWorld::player_voice_proximity_override,
        ),
    ] {
        let world = world.clone();
        let lookup = lua.create_function(move |_, id: LuaString| {
            let value = player_id(&id.as_bytes())
                .and_then(|player| query(world.as_ref()?, player))
                .unwrap_or_default();
            Ok(Vector::xyz(value))
        })?;
        globals.raw_set(name, wrap_query(lua, lookup, name, hash)?)?;
    }
    for (name, hash, query) in [
        (
            "GetPlayerMaxArmour",
            MAX_ARMOUR_HASH,
            (|protection: PlayerProtection| protection.max_armour) as fn(PlayerProtection) -> i32,
        ),
        ("GetPlayerMaxHealth", MAX_HEALTH_HASH, |protection| {
            protection.max_health
        }),
        ("GetPlayerTeam", TEAM_HASH, |protection| protection.team),
    ] {
        let world = world.clone();
        let lookup = lua.create_function(move |_, id: LuaString| {
            Ok(player_id(&id.as_bytes())
                .and_then(|id| world.as_ref()?.player_protection(id))
                .map_or(0, query))
        })?;
        globals.raw_set(name, wrap_query(lua, lookup, name, hash)?)?;
    }
    for (name, hash, query) in [
        (
            "GetAirDragMultiplierForPlayersVehicle",
            AIR_DRAG_HASH,
            (|state: PlayerModifiers| state.air_drag) as fn(PlayerModifiers) -> f32,
        ),
        (
            "GetPlayerMeleeWeaponDamageModifier",
            MELEE_DAMAGE_HASH,
            |state: PlayerModifiers| state.melee_damage,
        ),
        (
            "GetPlayerWeaponDamageModifier",
            WEAPON_DAMAGE_HASH,
            |state: PlayerModifiers| state.weapon_damage,
        ),
        (
            "GetPlayerWeaponDefenseModifier",
            WEAPON_DEFENSE_HASH,
            |state: PlayerModifiers| state.weapon_defense,
        ),
        (
            "GetPlayerWeaponDefenseModifier_2",
            WEAPON_DEFENSE_SECONDARY_HASH,
            |state: PlayerModifiers| state.weapon_defense_secondary,
        ),
    ] {
        let world = world.clone();
        let lookup = lua.create_function(move |_, id: LuaString| {
            Ok(player_id(&id.as_bytes())
                .and_then(|id| world.as_ref()?.player_modifiers(id))
                .map_or(0.0, query))
        })?;
        globals.raw_set(name, wrap_query(lua, lookup, name, hash)?)?;
    }
    for (name, hash, query) in [
        (
            "IsPlayerUsingSuperJump",
            SUPER_JUMP_HASH,
            (|world: &ScriptWorld, player| {
                world
                    .player_modifiers(player)
                    .is_some_and(|state| state.super_jump)
            }) as fn(&ScriptWorld, u16) -> bool,
        ),
        (
            "IsPlayerInFreeCamMode",
            FREE_CAMERA_HASH,
            ScriptWorld::player_uses_free_camera,
        ),
    ] {
        let world = world.clone();
        let lookup = lua.create_function(move |_, id: LuaString| {
            let enabled = player_id(&id.as_bytes())
                .is_some_and(|id| world.as_ref().is_some_and(|world| query(world, id)));
            Ok(if enabled {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?;
        globals.raw_set(name, wrap_query(lua, lookup, name, hash)?)?;
    }
    let world = world.clone();
    let lookup = lua.create_function(move |_, id: LuaString| {
        let invincible = player_id(&id.as_bytes())
            .and_then(|id| world.as_ref()?.player_protection(id))
            .is_some_and(|protection| protection.invincible);
        Ok(if invincible {
            Value::Integer(1)
        } else {
            Value::Boolean(false)
        })
    })?;
    let name = "GetPlayerInvincible";
    globals.raw_set(name, wrap_query(lua, lookup, name, INVINCIBLE_HASH)?)
}

fn register_voice(lua: &Lua, globals: &Table, sessions: Option<&Sessions>) -> mlua::Result<()> {
    let voice = sessions.and_then(Sessions::voice).cloned();
    let channels = voice.clone();
    let channel_arg = scalar_argument(lua, 0x2626_63c5)?;
    globals.raw_set(
        "MumbleCreateChannel",
        lua.create_function(move |_, channel: Value| {
            let id = channel_arg.call::<i32>(channel)?;
            if let Some(voice) = &channels {
                voice.create_channel(id);
            }
            Ok(Value::Integer(0x7fed_cafe))
        })?,
    )?;
    let muted = voice.clone();
    let player_arg = scalar_argument(lua, 0x1d5d_50c2)?;
    globals.raw_set(
        "MumbleIsPlayerMuted",
        lua.create_function(move |_, player: Value| {
            let player = player_arg.call::<i32>(player)?;
            Ok(
                if muted
                    .as_ref()
                    .is_some_and(|voice| voice.player_muted(player))
                {
                    Value::Integer(1)
                } else {
                    Value::Boolean(false)
                },
            )
        })?,
    )?;
    let scalar_arg = scalar_argument(lua, 0xcc6c_2eb1)?;
    globals.raw_set(
        "MumbleSetPlayerMuted",
        lua.create_function(move |_, (player, mute): (Value, Value)| {
            let player = scalar_arg.call::<i32>(player)?;
            let mute = scalar_arg.call::<i32>(mute)? != 0;
            if let Some(voice) = &voice {
                voice.set_player_muted(player, mute);
            }
            Ok(Value::Integer(0x7fed_cafe))
        })?,
    )
}

fn register_query<R: IntoLua>(
    lua: &Lua,
    globals: &Table,
    players: &Rc<Players>,
    name: &str,
    hash: i64,
    query: impl Fn(Option<&Sessions>, u32) -> R + 'static,
) -> mlua::Result<()> {
    let roster = Rc::clone(players);
    let lookup = lua.create_function(move |_, id: LuaString| {
        let id = script_player_id(&id.as_bytes()).unwrap_or_default();
        Ok(query(roster.sessions.as_ref(), id))
    })?;
    let wrapped = wrap_query(lua, lookup, name, hash)?;
    globals.raw_set(name, wrapped)
}

fn wrap_query(lua: &Lua, lookup: Function, name: &str, hash: i64) -> mlua::Result<Function> {
    lua.load(
        r#"
local lookup, native_string, null_id = ...
local fail = error
return function(id, ...)
    id = native_string(id)
    if id == nil then fail(null_id, 0) end
    return lookup(id, ...)
end
"#,
    )
    .set_name(name)
    .call::<Function>((
        lookup,
        string_argument(lua)?,
        format!("native {hash:016x}: Argument at index 0 was null."),
    ))
}

fn register_identifiers(lua: &Lua, globals: &Table, players: &Rc<Players>) -> mlua::Result<()> {
    register_query(
        lua,
        globals,
        players,
        "GetNumPlayerIdentifiers",
        NUM_IDENTIFIERS_HASH,
        |sessions, id| {
            i32::from(sessions.is_some_and(|sessions| sessions.player_ip_identifier(id).is_some()))
        },
    )?;

    let roster = Rc::clone(players);
    let index_slot = scalar_argument(lua, IDENTIFIER_HASH as u32)?;
    let by_index = lua.create_function(move |_, (id, index): (LuaString, Value)| {
        if index_slot.call::<i32>(index)? != 0 {
            return Ok(None);
        }
        Ok(roster.ip_identifier(&id))
    })?;
    let by_index = wrap_query(lua, by_index, "GetPlayerIdentifier", IDENTIFIER_HASH)?;
    globals.raw_set("GetPlayerIdentifier", by_index)?;

    let roster = Rc::clone(players);
    let by_type = lua.create_function(move |_, (id, prefix): (LuaString, Option<LuaString>)| {
        let Some(identifier) = roster.ip_identifier(&id) else {
            return Ok((None, false));
        };
        let Some(prefix) = prefix else {
            return Ok((None, true));
        };
        let matches = identifier
            .as_bytes()
            .starts_with(c_string(&prefix.as_bytes()));
        Ok((matches.then_some(identifier), false))
    })?;
    let by_type = lua
        .load(
            r#"
local lookup, native_string, null_id, null_type = ...
local fail = error
return function(id, prefix)
    id = native_string(id)
    prefix = native_string(prefix)
    if id == nil then fail(null_id, 0) end
    local identifier, missing_type = lookup(id, prefix)
    if missing_type then fail(null_type, 0) end
    return identifier
end
"#,
        )
        .set_name("GetPlayerIdentifierByType")
        .call::<Function>((
            by_type,
            string_argument(lua)?,
            format!("native {IDENTIFIER_BY_TYPE_HASH:016x}: Argument at index 0 was null."),
            format!("native {IDENTIFIER_BY_TYPE_HASH:016x}: Argument at index 1 was null."),
        ))?;
    globals.raw_set("GetPlayerIdentifierByType", by_type)
}
