use mlua::{Lua, LuaString, Table, Value};

use super::super::arguments::{c_string, scalar_argument, string_argument};
use super::super::players::player_id;
use super::entity;
use crate::scripting::administration::invalid_argument;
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
            let name = string
                .call::<Option<LuaString>>(name)?
                .ok_or_else(|| invalid_argument(0x2b9d_4f50, 0))?;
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
    let handle_slot = scalar_argument(lua, 0x3ac9_0869)?;
    globals.raw_set(
        "DoesEntityExist",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            let exists = read
                .as_ref()
                .and_then(|world| world.entity_for_handle(handle))
                .is_some();
            Ok(if exists {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x4a55_7117)?;
    globals.raw_set(
        "GetVehicleLockOnTarget",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let target = entity(read.as_ref(), handle)?
                .and_then(|entity| {
                    let target = entity.flags.aircraft_lock_on.target;
                    (target != 0).then_some(target)
                })
                .and_then(|target| read.as_ref()?.entity_for_object(target));
            Ok(target.map_or(0, |entity| entity.handle))
        })?,
    )?;

    let read = world.clone();
    let id_slot = scalar_argument(lua, 0x5b91_2c3f)?;
    globals.raw_set(
        "NetworkGetEntityFromNetworkId",
        lua.create_function(move |_, id: Value| {
            let id = id_slot.call::<i32>(id)?;
            Ok(u16::try_from(id)
                .ok()
                .and_then(|id| read.as_ref()?.entity_for_object(id))
                .map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, query) in [
        (
            "GetPlayerPed",
            ScriptWorld::player_ped as fn(&ScriptWorld, u16) -> Option<i32>,
        ),
        ("GetPlayerRoutingBucket", ScriptWorld::player_bucket),
    ] {
        let read = world.clone();
        let stringify = string_argument(lua)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, id: Value| {
                let text = stringify.call::<Option<LuaString>>(id)?;
                Ok(text
                    .as_ref()
                    .and_then(|text| player_id(&text.as_bytes()))
                    .and_then(|id| query(read.as_ref()?, id))
                    .unwrap_or_default())
            })?,
        )?;
    }
    Ok(())
}
