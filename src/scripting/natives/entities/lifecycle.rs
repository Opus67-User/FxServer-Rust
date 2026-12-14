use mlua::{Error, Function, Lua, Table, Value};

use super::super::arguments::scalar_argument;
use super::{entity, int};
use crate::server::{OrphanMode, ScriptWorld};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    let read = world.clone();
    let slot = scalar_argument(lua, 0x9c9a_3be0)?;
    globals.raw_set(
        "HasEntityBeenMarkedAsNoLongerNeeded",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let marked = match (read.as_ref(), handle) {
                (Some(world), handle) if handle != 0 => world
                    .entity_marked_as_no_longer_needed(handle)
                    .ok_or_else(|| {
                        Error::runtime(format!("Tried to access invalid entity: {handle}"))
                    })?,
                _ => false,
            };
            Ok(if marked {
                int(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x523b_a3da)?;
    globals.raw_set(
        "DeleteTrain",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            if entity(write.as_ref(), handle)?.is_some()
                && let Some(world) = &write
            {
                world.delete_train(handle);
            }
            Ok(Value::Boolean(false))
        })?,
    )?;
    let write = world.clone();
    let handle_slot = scalar_argument(lua, 0xfaa3_d236)?;
    globals.raw_set(
        "DeleteEntity",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            if entity(write.as_ref(), handle)?.is_some()
                && let Some(world) = &write
            {
                world.request_entity_deletion(handle);
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x489e_9162)?;
    globals.raw_set(
        "SetEntityOrphanMode",
        lua.create_function(move |_, (handle, mode): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let mode = slot.call::<i32>(mode)?;
            if handle != 0 && let Some(world) = &write {
                entity(Some(world), handle)?;
                let policy = OrphanMode::from_raw(mode).ok_or_else(|| {
                    Error::runtime(format!(
                        "Tried to set entities ({handle}) orphan mode to an invalid orphan mode: {mode}"
                    ))
                })?;
                world.set_entity_orphan_mode(handle, policy);
            }
            Ok(())
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x91b3_8fb6)?;
    let read_remote_scene_permission = lua.create_function(move |_, handle: Value| {
        let handle = slot.call::<i32>(handle)?;
        Ok(entity(read.as_ref(), handle)?.map_or(0, |entity| entity.remote_scene_permission))
    })?;
    let read = read_remote_scene_permission.clone();
    globals.raw_set(
        "GetEntityRemoteSyncedScenesAllowed",
        lua.create_function(move |_, handle: Value| {
            let permission = read.call::<u8>(handle)?;
            Ok(if permission == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(i64::from(permission))
            })
        })?,
    )?;
    raw.push((0x91b3_8fb6, read_remote_scene_permission));

    let write = world.clone();
    let slot = scalar_argument(lua, 0xd3fc_9d88)?;
    let write_remote_scene_permission =
        lua.create_function(move |_, (handle, allow): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let permission = slot.call::<i32>(allow)? as u8;
            let Some(world) = &write else { return Ok(0) };
            if handle == 0 {
                return Ok(0);
            }
            if !world.set_remote_scene_permission(handle, permission) {
                return Err(Error::runtime(format!(
                    "Tried to access invalid entity: {handle}"
                )));
            }
            Ok(1)
        })?;
    let write = write_remote_scene_permission.clone();
    globals.raw_set(
        "SetEntityRemoteSyncedScenesAllowed",
        lua.create_function(move |_, (handle, allow): (Value, Value)| {
            Ok(if write.call::<i32>((handle, allow))? == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(0x7fed_cafe)
            })
        })?,
    )?;
    raw.push((0xd3fc_9d88, write_remote_scene_permission));
    Ok(())
}
