use std::{cell::RefCell, rc::Rc};

use mlua::{Function, IntoLua, Lua, LuaString, Table, Value};

use super::{
    arguments::{
        ScalarArgument, argument_factory, c_string, convert_string, null_argument_message,
        scalar_argument, string_argument,
    },
    text_queries::{Answer, NullError, indexed_text_query, text_query},
    vectors::Vector,
};
use crate::{
    scripting::ScriptResources,
    server::{
        DECOY_NEEDS_ONESYNC, DecoyAction, DecoyBehavior, PlayerModifiers, PlayerProtection,
        PlayerSnapshot, PlayerWanted, ScriptWorld, Sessions,
    },
};

pub(super) const CAMERA_ROTATION_HASH: i64 = 0x433c_765d;
pub(super) const FOCUS_POSITION_HASH: i64 = 0x586f_80ff;
pub(super) const VOICE_PROXIMITY_HASH: i64 = 0xffee_f513;
pub(super) const HOST_ID_HASH: i64 = 0x5f70_f5a3;
pub(super) const DROP_PLAYER_HASH: i64 = 0xba06_13e1;
pub(super) const SET_PLAYER_NAME_HASH: i64 = 0xd985_7112;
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
pub(super) const PEER_STATISTICS_HASH: i64 = 0x9a92_8294;
pub(super) const LAST_MESSAGE_HASH: i64 = 0x427e_8e6a;
pub(super) const TIME_ONLINE_HASH: i64 = 0x67d2_e605;
pub(super) const NUM_TOKENS_HASH: i64 = 0x619e_4a3d;
pub(super) const TOKEN_HASH: i64 = 0x54c0_6897;
pub(super) const NUM_IDENTIFIERS_HASH: i64 = 0xff7f_66ab;
pub(super) const IDENTIFIER_HASH: i64 = 0x7302_dbcf;
pub(super) const IDENTIFIER_BY_TYPE_HASH: i64 = 0xa61c_8fc6;
pub(super) const PLAYER_FROM_BAG_HASH: i64 = 0xa561_35e0;
pub(super) const SET_PLAYER_DECOY: u32 = 0xd1a8_989d;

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

    pub(super) fn connected_snapshot(&self, id: u16) -> Option<PlayerSnapshot> {
        self.sessions.as_ref()?.connected_snapshot(id)
    }

    pub(in crate::scripting) fn session_identifiers(
        &self,
        id: u16,
    ) -> Option<std::sync::Arc<[String]>> {
        self.sessions.as_ref()?.player_identifiers(id.into())
    }

    pub(super) fn identifiers(&self, id: &LuaString) -> Option<std::sync::Arc<[String]>> {
        self.sessions
            .as_ref()?
            .player_identifiers(script_player_id(&id.as_bytes())?)
    }
}

pub(super) fn player_id(bytes: &[u8]) -> Option<u16> {
    u16::try_from(script_player_id(bytes)?).ok()
}

pub(super) fn strict_player_id(bytes: &[u8], hash: u32) -> mlua::Result<Option<u16>> {
    Ok(u16::try_from(strict_integer(bytes, hash)?).ok())
}

pub(super) fn strict_integer(bytes: &[u8], hash: u32) -> mlua::Result<i32> {
    let text = String::from_utf8_lossy(c_string(bytes)).into_owned();
    let text = text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let sign = usize::from(text.starts_with(['+', '-']));
    let digits = text[sign..].bytes().take_while(u8::is_ascii_digit).count();
    let error = |reason| mlua::Error::runtime(format!("native {hash:016x}: {reason}"));
    if digits == 0 {
        return Err(error("invalid stoi argument"));
    }
    text[..sign + digits]
        .parse()
        .map_err(|_| error("stoi argument out of range"))
}

pub(super) fn script_player_id(bytes: &[u8]) -> Option<u32> {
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
        "GetHostId",
        lua.create_function(move |_, ()| {
            Ok(roster
                .sessions
                .as_ref()
                .and_then(Sessions::legacy_host_id)
                .map(|id| id.to_string()))
        })?,
    )?;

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
    let index_slot = ScalarArgument::new(lua, 0xc8a9_ce08)?;
    globals.raw_set(
        "GetPlayerFromIndex",
        lua.create_function(move |_, index: Value| {
            let index = index_slot.word(index)?;
            Ok(roster
                .snapshot
                .borrow()
                .get(index as usize)
                .and_then(PlayerSnapshot::id)
                .map(|id| id.to_string()))
        })?,
    )?;

    let roster = Rc::clone(players);
    let exists = text_query(lua, 0x1203_8599, NullError::RustError, move |text| {
        Answer::Flag(script_player_id(text).is_some_and(|id| {
            roster
                .sessions
                .as_ref()
                .is_some_and(|sessions| sessions.has_player(id))
        }))
    })?;
    globals.raw_set("DoesPlayerExist", exists)?;

    let roster = Rc::clone(players);
    let name = text_query(lua, 0x406b_4b20, NullError::RustError, move |text| {
        Answer::text(
            script_player_id(text).and_then(|id| roster.sessions.as_ref()?.player_name(id)),
        )
    })?;
    globals.raw_set("GetPlayerName", name)?;

    register_query(
        lua,
        globals,
        players,
        "GetPlayerGuid",
        GUID_HASH,
        |sessions, id| Answer::text(sessions.and_then(|sessions| sessions.player_guid(id))),
    )?;
    register_query(
        lua,
        globals,
        players,
        "GetPlayerEndpoint",
        ENDPOINT_HASH,
        |sessions, id| Answer::text(sessions.and_then(|sessions| sessions.player_endpoint(id))),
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
            let value = sessions.and_then(|sessions| query(sessions, u16::try_from(id).ok()?));
            Answer::Integer(value.unwrap_or(missing))
        })?;
    }
    register_peer_statistics(lua, globals, players)?;
    register_identifiers(lua, globals, players)?;
    register_commerce(lua, globals, players)?;
    register_voice(lua, globals, players.sessions.as_ref())?;

    let roster = Rc::clone(players);
    let player = text_query(
        lua,
        PLAYER_FROM_BAG_HASH as u32,
        NullError::LuaText,
        move |bag| {
            let player = bag
                .strip_prefix(b"player:")
                .and_then(player_id)
                .filter(|&id| {
                    roster
                        .sessions
                        .as_ref()
                        .is_some_and(|sessions| sessions.has_player(u32::from(id)))
                });
            Answer::Integer(player.unwrap_or_default().into())
        },
    )?;
    globals.raw_set("GetPlayerFromStateBagName", player)
}

fn decoy_control(lua: &Lua, world: ScriptWorld, player: u16, decoy: u16) -> mlua::Result<Function> {
    lua.create_function(move |lua, request: String| {
        let answer = match request.as_str() {
            "result" => world.decoy_answer(player, decoy).map(|answer| {
                answer.map_or(Value::Boolean(false), |done| Value::Integer(done.into()))
            }),
            "coords" => world
                .decoy_coords(player, decoy)
                .map(|place| match place {
                    Some(place) => lua.create_sequence_from(place).map(Value::Table),
                    None => Ok(Value::Boolean(false)),
                })
                .transpose()?,
            name => DecoyAction::named(name)
                .and_then(|action| world.ask_decoy(player, decoy, action))
                .map(Value::Boolean),
        };
        Ok(answer.unwrap_or(Value::Nil))
    })
}

pub(super) fn register_decoy(
    lua: &Lua,
    globals: &Table,
    resources: &ScriptResources,
) -> mlua::Result<()> {
    let sessions = resources.players.sessions.clone();
    let world = resources.world.clone();
    let stringify = string_argument(lua)?;
    let slot = ScalarArgument::new(lua, SET_PLAYER_DECOY)?;
    let source = globals.clone();
    let director = move |lua: &Lua| -> mlua::Result<Function> {
        let citizen: Table = source.raw_get("Citizen")?;
        crate::scripting::builtin::load!(lua, "@SetPlayerDecoy", include_str!("decoy.lua"))?.call((
            lua.create_sequence_from(DecoyAction::names())?,
            citizen.get::<Function>("CreateThreadNow")?,
            citizen.get::<Function>("Wait")?,
            source.get::<Function>("vector3")?,
        ))
    };
    globals.raw_set(
        "SetPlayerDecoy",
        lua.create_function(
            move |lua,
                  (player, duration, x, y, z, hide, ai, callback): (
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
            )| {
                let player = convert_string(&stringify, player, SET_PLAYER_DECOY, 0)?;
                let duration = slot.word(duration)?;
                let mut place = [0.0; 3];
                for (coordinate, value) in place.iter_mut().zip([x, y, z]) {
                    *coordinate = slot.real(value)?;
                }
                let place = Some(place).filter(|place| *place != [0.0; 3]);
                let on_unless_set = |value: Value| {
                    Ok::<_, mlua::Error>(value.is_nil() || slot.word(value)? as u8 != 0)
                };
                let (hide, ai) = (on_unless_set(hide)?, on_unless_set(ai)?);
                let callback = match callback {
                    Value::Nil => None,
                    Value::Function(callback) => Some(callback),
                    _ => {
                        crate::console::error!(
                            "SetPlayerDecoy: The last argument must be a function that gets the decoy."
                        );
                        return Ok(0);
                    }
                };
                let (Some(world), Some(sessions)) = (&world, &sessions) else {
                    crate::console::error!("SetPlayerDecoy: {DECOY_NEEDS_ONESYNC}");
                    return Ok(0);
                };
                let player = player_id(&player.as_bytes());
                if duration == 0 {
                    return Ok(i32::from(player.is_some_and(|id| world.stop_decoy(id))));
                }
                let started = player
                    .and_then(|id| Some((id, sessions.player_name(id.into())?)))
                    .ok_or_else(|| "This player is not connected.".to_owned())
                    .and_then(|(id, name)| {
                        let behavior = DecoyBehavior::new(hide, ai);
                        let decoy =
                            world.start_decoy(id, &name, duration, place, behavior, || {
                                sessions.reserve_decoy_id()
                            })?;
                        Ok((id, decoy))
                    });
                let (player, decoy) = match started {
                    Ok(started) => started,
                    Err(reason) => {
                        crate::console::error!("SetPlayerDecoy: {reason}");
                        return Ok(0);
                    }
                };
                if let Some(callback) = callback {
                    let control = decoy_control(lua, world.clone(), player, decoy)?;
                    director(lua)?.call::<()>((player, decoy, control, callback))?;
                }
                Ok(1)
            },
        )?,
    )
}

pub(super) fn register_administration(
    lua: &Lua,
    globals: &Table,
    resources: &ScriptResources,
    resource: &str,
) -> mlua::Result<[(i64, Function); 2]> {
    let owner = resource.to_owned();
    let sessions = resources.players.sessions.clone();
    let events = Rc::clone(&resources.events);
    let rename = lua.create_function(move |_, (id, name): (LuaString, Option<LuaString>)| {
        let Some(sessions) = &sessions else {
            return Ok((0, false));
        };
        let Some(id) = script_player_id(&id.as_bytes()) else {
            return Ok((0, false));
        };
        let Some(name) = name else {
            return Ok((0, sessions.player_name(id).is_some()));
        };
        let name = normalize_name(c_string(&name.as_bytes()));
        if name.is_empty() {
            return Ok((0, false));
        }
        let Some(old) = sessions.rename_player(id, name.clone(), &owner) else {
            return Ok((0, false));
        };
        events.queue_player_rename(id, &old, &name, &owner);
        Ok((1, false))
    })?;

    let owner = resource.to_owned();
    let sessions = resources.players.sessions.clone();
    let events = Rc::clone(&resources.events);
    let world = resources.world.clone();
    let drop = lua.create_function(move |_, (id, reason): (LuaString, Option<LuaString>)| {
        let Some(sessions) = &sessions else {
            return Ok((0, false));
        };
        let Some((id, player)) =
            player_id(&id.as_bytes()).and_then(|id| Some((id, sessions.connected_snapshot(id)?)))
        else {
            return Ok((0, false));
        };
        let Some(reason) = reason else {
            return Ok((0, true));
        };
        if sessions.begin_drop(&player) {
            let bytes = reason.as_bytes();
            let reason = match c_string(&bytes) {
                [] => b"Dropped.".to_vec(),
                reason => reason.to_vec(),
            };
            let dispatch = || events.trigger_player_drop(u32::from(id), &reason, &owner, 1);
            if let Some(world) = &world
                && let Some(ped) = world.last_removed_player_ped(id)
            {
                world.with_departing_player(ped, dispatch);
            } else {
                dispatch();
            }
            sessions.finish_drop(player, reason);
        }
        Ok((1, false))
    })?;

    Ok([
        (
            SET_PLAYER_NAME_HASH,
            wrap_administration(
                lua,
                globals,
                "SetPlayerName",
                SET_PLAYER_NAME_HASH,
                rename,
                1,
            )?,
        ),
        (
            DROP_PLAYER_HASH,
            wrap_administration(
                lua,
                globals,
                "DropPlayer",
                DROP_PLAYER_HASH,
                drop,
                0x7fed_cafe,
            )?,
        ),
    ])
}

fn wrap_administration(
    lua: &Lua,
    globals: &Table,
    name: &str,
    hash: i64,
    run: Function,
    success: i64,
) -> mlua::Result<Function> {
    let (named, raw) = lua
        .load(
            r#"
local run, convert, prefix, success = ...
local fail = error

local function raw(id, text)
    if id == nil then fail(prefix .. "Argument at index 0 was null.", 0) end
    local result, missing_text = run(id, text)
    if missing_text then fail(prefix .. "Argument at index 1 was null.", 0) end
    return result
end

local function named(id, text)
    if raw(convert(id), convert(text)) == 0 then return false end
    return success
end

return named, raw
"#,
        )
        .set_name(name)
        .call::<(Function, Function)>((
            run,
            string_argument(lua)?,
            format!("native {hash:016x}: "),
            success,
        ))?;
    globals.raw_set(name, named)?;
    Ok(raw)
}

fn normalize_name(bytes: &[u8]) -> String {
    let mut remaining = &bytes[..bytes.len().min(200)];
    let mut name = String::new();
    loop {
        match std::str::from_utf8(remaining) {
            Ok(valid) => {
                name.push_str(valid);
                return name;
            }
            Err(error) => {
                let (prefix, invalid) = remaining.split_at(error.valid_up_to());
                name.push_str(std::str::from_utf8(prefix).expect("valid UTF-8 prefix"));
                name.push('�');
                let replacement_len = if matches!(invalid[0], 0xc0..=0xf7) {
                    1 + invalid[1..]
                        .iter()
                        .take_while(|&&byte| matches!(byte, 0x80..=0xbf))
                        .count()
                } else {
                    1
                };
                remaining = &invalid[replacement_len..];
            }
        }
    }
}

fn register_peer_statistics(lua: &Lua, globals: &Table, players: &Rc<Players>) -> mlua::Result<()> {
    let roster = Rc::clone(players);
    let lookup = lua.create_function(move |_, (id, index): (LuaString, u8)| {
        let statistics = script_player_id(&id.as_bytes())
            .and_then(|id| roster.sessions.as_ref()?.player_peer_statistics(id));
        Ok(statistics.map_or(Some(0), |statistics| statistics.value(index)))
    })?;
    let wrapped = crate::scripting::builtin::load!(lua, "GetPlayerPeerStatistics", r#"
local lookup, str, scalar = ...
local fail = error

return function(id, index)
    id, index = str(id), scalar(index) & 0xff
    if id == nil then
        fail("native 000000009a928294: Argument at index 0 was null.", 0)
    end
    local statistic = lookup(id, index)
    if statistic == nil then
        fail("native 000000009a928294: Argument 1 is out of range, max peer statistics is 7, got " .. index, 0)
    end
    return statistic
end
"#)?
        .call::<Function>((
            lookup,
            string_argument(lua)?,
            scalar_argument(lua, PEER_STATISTICS_HASH as u32)?,
        ))?;
    globals.raw_set("GetPlayerPeerStatistics", wrapped)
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
        globals.raw_set(name, wrap_query(lua, lookup, hash)?)?;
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
        globals.raw_set(name, wrap_query(lua, lookup, hash)?)?;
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
        globals.raw_set(name, wrap_query(lua, lookup, hash)?)?;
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
        globals.raw_set(name, wrap_query(lua, lookup, hash)?)?;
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
    globals.raw_set(name, wrap_query(lua, lookup, INVINCIBLE_HASH)?)
}

pub(super) fn register_wanted(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    register_wanted_query(
        lua,
        globals,
        world,
        "GetPlayerFakeWantedLevel",
        0x0098_d244,
        |wanted| wanted.fake_level,
    )?;
    register_wanted_query(
        lua,
        globals,
        world,
        "GetPlayerWantedLevel",
        0xbdcd_d163,
        |wanted| wanted.level,
    )?;
    register_wanted_query(
        lua,
        globals,
        world,
        "GetPlayerWantedCentrePosition",
        0x821f_2d2c,
        |wanted| Vector::xyz(wanted.centre),
    )?;
    register_wanted_query(
        lua,
        globals,
        world,
        "IsPlayerEvadingWantedLevel",
        0x89a3_881a,
        |wanted| {
            if wanted.evading {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            }
        },
    )?;

    let world = world.clone();
    let selector = scalar_argument(lua, 0x7ade_63e1)?;
    let lookup = lua.create_function(move |_, (id, last): (LuaString, Value)| {
        let last = selector.call::<i32>(last)? as u8 != 0;
        let wanted = wanted_state(world.as_ref(), &id);
        Ok(if last {
            wanted.last_duration
        } else {
            wanted.duration
        })
    })?;
    let name = "GetPlayerTimeInPursuit";
    globals.raw_set(name, wrap_query(lua, lookup, 0x7ade_63e1)?)
}

fn register_wanted_query<R: IntoLua>(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    name: &'static str,
    hash: i64,
    query: impl Fn(PlayerWanted) -> R + 'static,
) -> mlua::Result<()> {
    let world = world.clone();
    let lookup =
        lua.create_function(move |_, id: LuaString| Ok(query(wanted_state(world.as_ref(), &id))))?;
    globals.raw_set(name, wrap_query(lua, lookup, hash)?)
}

fn wanted_state(world: Option<&ScriptWorld>, id: &LuaString) -> PlayerWanted {
    player_id(&id.as_bytes())
        .and_then(|id| world?.player_wanted(id))
        .unwrap_or_default()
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
            Ok(false)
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
            Ok(false)
        })?,
    )
}

fn register_query(
    lua: &Lua,
    globals: &Table,
    players: &Rc<Players>,
    name: &'static str,
    hash: i64,
    query: impl Fn(Option<&Sessions>, u32) -> Answer + 'static,
) -> mlua::Result<()> {
    let roster = Rc::clone(players);
    let query = text_query(lua, hash as u32, NullError::LuaText, move |id| {
        let id = script_player_id(id).unwrap_or_default();
        query(roster.sessions.as_ref(), id)
    })?;
    globals.raw_set(name, query)
}

pub(super) fn wrap_query(lua: &Lua, lookup: Function, hash: i64) -> mlua::Result<Function> {
    const SOURCE: &str = r#"
local lookup, native_string, null_id = ...
local fail = error
return function(id, ...)
    id = native_string(id)
    if id == nil then fail(null_id, 0) end
    return lookup(id, ...)
end
"#;
    argument_factory(lua, "Player query", |lua| {
        crate::scripting::builtin::load!(lua, "Player query", SOURCE)
    })?
    .call((
        lookup,
        string_argument(lua)?,
        null_argument_message(hash, 0),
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
            let ids = sessions.and_then(|sessions| sessions.player_identifiers(id));
            Answer::Integer(ids.map_or(0, |ids| ids.len() as i32))
        },
    )?;

    let roster = Rc::clone(players);
    let token = indexed_text_query(lua, TOKEN_HASH as u32, move |id, index| {
        script_player_id(id)
            .and_then(|id| roster.sessions.as_ref()?.player_tokens(id))
            .map_or(Answer::Nothing, |tokens| Answer::Listed(tokens, index))
    })?;
    globals.raw_set("GetPlayerToken", token)?;
    register_query(
        lua,
        globals,
        players,
        "GetNumPlayerTokens",
        NUM_TOKENS_HASH,
        |sessions, id| {
            let tokens = sessions.and_then(|sessions| sessions.player_tokens(id));
            Answer::Integer(tokens.map_or(0, |tokens| tokens.len() as i32))
        },
    )?;

    let roster = Rc::clone(players);
    let by_index = indexed_text_query(lua, IDENTIFIER_HASH as u32, move |id, index| {
        script_player_id(id)
            .and_then(|id| roster.sessions.as_ref()?.player_identifiers(id))
            .map_or(Answer::Nothing, |ids| Answer::Listed(ids, index))
    })?;
    globals.raw_set("GetPlayerIdentifier", by_index)?;

    let roster = Rc::clone(players);
    let by_type = lua.create_function(move |_, (id, prefix): (LuaString, Option<LuaString>)| {
        let Some(identifiers) = roster.identifiers(&id) else {
            return Ok((None, false));
        };
        let Some(prefix) = prefix else {
            return Ok((None, true));
        };
        let prefix = prefix.as_bytes();
        let identifier = identifiers
            .iter()
            .find(|id| id.as_bytes().starts_with(c_string(&prefix)));
        Ok((identifier.cloned(), false))
    })?;
    let by_type = crate::scripting::builtin::load!(
        lua,
        "GetPlayerIdentifierByType",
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
"#
    )?
    .call::<Function>((
        by_type,
        string_argument(lua)?,
        null_argument_message(IDENTIFIER_BY_TYPE_HASH, 0),
        null_argument_message(IDENTIFIER_BY_TYPE_HASH, 1),
    ))?;
    globals.raw_set("GetPlayerIdentifierByType", by_type)
}

pub(super) const LOAD_COMMERCE: i64 = 0x7995_539e;
pub(super) const COMMERCE_LOADED: i64 = 0x1d14_f4fe;
pub(super) const OWNS_SKU: i64 = 0xdef0_480b;

fn register_commerce(lua: &Lua, globals: &Table, players: &Rc<Players>) -> mlua::Result<()> {
    fn result(value: bool) -> Value {
        if value {
            Value::Integer(1)
        } else {
            Value::Boolean(false)
        }
    }
    register_query(
        lua,
        globals,
        players,
        "LoadPlayerCommerceDataExt",
        LOAD_COMMERCE,
        |sessions, id| Answer::Flag(sessions.is_some_and(|sessions| sessions.load_commerce(id))),
    )?;
    register_query(
        lua,
        globals,
        players,
        "IsPlayerCommerceInfoLoadedExt",
        COMMERCE_LOADED,
        |sessions, id| Answer::Flag(sessions.is_some_and(|sessions| sessions.commerce_loaded(id))),
    )?;
    let roster = Rc::clone(players);
    let scalar = scalar_argument(lua, OWNS_SKU as u32)?;
    let owns = lua.create_function(move |_, (id, value): (LuaString, Value)| {
        let sku = scalar.call::<i32>(value)?;
        Ok(result(script_player_id(&id.as_bytes()).is_some_and(|id| {
            roster
                .sessions
                .as_ref()
                .is_some_and(|sessions| sessions.owns_sku(id, sku))
        })))
    })?;
    globals.raw_set("DoesPlayerOwnSkuExt", wrap_query(lua, owns, OWNS_SKU)?)
}

#[test]
fn player_setters_reject_the_same_ids_as_stock() {
    let id = |text: &str| strict_player_id(text.as_bytes(), 0x54ea_5bcc);
    for (text, expected) in [
        ("5", Some(5)),
        (" +5x", Some(5)),
        ("-1", None),
        ("99999", None),
    ] {
        assert_eq!(id(text).unwrap(), expected, "{text}");
    }
    for (text, reason) in [
        ("", "invalid stoi argument"),
        ("abc", "invalid stoi argument"),
        ("99999999999", "stoi argument out of range"),
    ] {
        let error = id(text).unwrap_err().to_string();
        assert!(
            error.contains(&format!("native 0000000054ea5bcc: {reason}")),
            "{error}"
        );
    }
}
