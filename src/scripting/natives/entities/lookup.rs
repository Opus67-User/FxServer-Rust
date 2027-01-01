use mlua::Value;

use super::super::arguments::{c_string, convert_string, string_argument};
use super::super::players::player_id;
use super::super::text_queries::{Answer, NullError, text_query};
use super::queries::{Queries, Reply};
use crate::server::ScriptWorld;

pub(super) fn register(queries: &Queries) -> mlua::Result<()> {
    queries.any_handle(
        "DoesEntityExist",
        0x3ac9_0869,
        Reply::Flag(false),
        |world, handle| Some(Reply::Flag(world.entity_exists(handle))),
    )?;
    queries.related(
        "GetVehicleLockOnTarget",
        0x4a55_7117,
        Reply::Integer(0),
        1,
        |world, entity, _| {
            let target = entity.flags.aircraft_lock_on.target;
            let target = world.entity_for_object((target != 0).then_some(target)?)?;
            Some(Reply::Integer(target.handle))
        },
    )?;
    queries.any_handle(
        "NetworkGetEntityFromNetworkId",
        0x5b91_2c3f,
        Reply::Integer(0),
        |world, id| {
            let entity = world.entity_for_object(u16::try_from(id).ok()?)?;
            Some(Reply::Integer(entity.handle))
        },
    )?;
    let Queries {
        lua,
        globals,
        world,
    } = *queries;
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
        let lookup = text_query(lua, hash, NullError::LuaText, move |id| {
            let value = player_id(id).and_then(|id| query(read.as_ref()?, id));
            Answer::Integer(value.unwrap_or_default())
        })?;
        globals.raw_set(name, lookup)?;
    }
    Ok(())
}
