use mlua::{Lua, LuaString, Table, Value};

use super::super::arguments::{ScalarArgument, c_string, convert_string, string_argument};
use super::super::players::{player_id, wrap_query};
use super::entity;
use crate::server::ScriptWorld;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    for (name, kind) in [
        ("GetAllPeds", 1),
        ("GetAllVehicles", 2),
        ("GetAllObjects", 3),
    ] {
        let world = world.clone();
        globals.raw_set(
            name,
            lua.create_function(move |lua, ()| {
                lua.create_sequence_from(
                    world
                        .as_ref()
                        .map_or_else(Vec::new, |world| world.entity_pool(kind)),
                )
            })?,
        )?;
    }

    let read = world.clone();
    let string = string_argument(lua)?;
    globals.raw_set(
        "GetGamePool",
        lua.create_function(move |lua, name: Value| {
            let name = convert_string(&string, name, 0x2b9d_4f50, 0)?;
            let kind = match c_string(&name.as_bytes()) {
                b"CPed" => 1,
                b"CVehicle" => 2,
                b"CObject" | b"CNetObject" => 3,
                _ => 0,
            };
            lua.create_sequence_from(
                read.as_ref()
                    .map_or_else(Vec::new, |world| world.entity_pool(kind)),
            )
        })?,
    )?;

    let read = world.clone();
    let handle_slot = ScalarArgument::new(lua, 0x3ac9_0869)?;
    globals.raw_set(
        "DoesEntityExist",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.word(handle)?;
            let exists = read
                .as_ref()
                .is_some_and(|world| world.entity_exists(handle));
            Ok(if exists {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x4a55_7117)?;
    globals.raw_set(
        "GetVehicleLockOnTarget",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            let target = entity(read.as_ref(), handle, &slot)?
                .and_then(|entity| {
                    let target = entity.flags.aircraft_lock_on.target;
                    (target != 0).then_some(target)
                })
                .and_then(|target| read.as_ref()?.entity_for_object(target));
            Ok(target.map_or(0, |entity| entity.handle))
        })?,
    )?;

    let read = world.clone();
    let id_slot = ScalarArgument::new(lua, 0x5b91_2c3f)?;
    globals.raw_set(
        "NetworkGetEntityFromNetworkId",
        lua.create_function(move |_, id: Value| {
            let id = id_slot.word(id)?;
            Ok(u16::try_from(id)
                .ok()
                .and_then(|id| read.as_ref()?.entity_for_object(id))
                .map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, hash, query) in [
        (
            "GetPlayerPed",
            0x6e31_e993,
            ScriptWorld::player_ped as fn(&ScriptWorld, u16) -> Option<i32>,
        ),
        (
            "GetPlayerRoutingBucket",
            0x5244_1c34,
            ScriptWorld::player_bucket,
        ),
    ] {
        let read = world.clone();
        let lookup = lua.create_function(move |_, id: LuaString| {
            Ok(player_id(&id.as_bytes())
                .and_then(|id| query(read.as_ref()?, id))
                .unwrap_or_default())
        })?;
        globals.raw_set(name, wrap_query(lua, lookup, name, hash)?)?;
    }
    Ok(())
}
