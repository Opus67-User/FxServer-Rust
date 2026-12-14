use std::rc::Rc;

use mlua::{Error, Function, Lua, LuaString, Table, Value};

use super::super::arguments::{c_string, scalar_argument, string_argument};
use super::super::players::player_id;
use super::{entity, int};
use crate::scripting::ScriptResources;
use crate::scripting::administration::invalid_argument;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resources: &ScriptResources,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    let world = &resources.world;
    let events = &resources.events;
    let write = world.clone();
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let bucket_slot = scalar_argument(lua, 0x6504_eb38)?;
    globals.raw_set(
        "SetPlayerRoutingBucket",
        lua.create_function(move |_, (id, bucket): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            let bucket = bucket_slot.call::<i32>(bucket)?;
            if let Some(text) = text
                && let Some(id) = player_id(&text.as_bytes())
                && let Some(world) = &write
                && bucket >= 0
                && let Some(previous) = world.set_player_bucket(id, bucket)
            {
                bus.trigger_args(
                    b"onPlayerBucketChange",
                    [Value::String(text), int(bucket), int(previous)],
                )?;
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let bus = Rc::clone(events);
    let value_slot = scalar_argument(lua, 0x635e_5289)?;
    globals.raw_set(
        "SetEntityRoutingBucket",
        lua.create_function(move |_, (handle, bucket): (Value, Value)| {
            let handle = value_slot.call::<i32>(handle)?;
            let bucket = value_slot.call::<i32>(bucket)?;
            let found = entity(write.as_ref(), handle)?;
            if let (Some(world), Some(found)) = (&write, found) {
                if bucket >= 0 {
                    world.set_entity_bucket(handle, bucket);
                }
                bus.trigger_args(
                    b"onEntityBucketChange",
                    [int(handle), int(bucket), int(found.bucket)],
                )?;
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let radius_slot = scalar_argument(lua, 0x8a2f_bad4)?;
    let player_radius =
        lua.create_function(move |_, (id, radius): (Option<LuaString>, Value)| {
            let radius = f32::from_bits(radius_slot.call::<i32>(radius)? as u32);
            let Some(id) = id.and_then(|text| player_id(&text.as_bytes())) else {
                return Ok(0);
            };
            Ok(i32::from(write.as_ref().is_some_and(|world| {
                world.set_player_culling_radius(id, radius)
            })))
        })?;
    raw.push((0x8a2f_bad4, player_radius.clone()));
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "SetPlayerCullingRadius",
        lua.create_function(move |_, (id, radius): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            player_radius.call::<()>((text, radius))
        })?,
    )?;

    let write = world.clone();
    let value_slot = scalar_argument(lua, 0xd3a1_83a3)?;
    let entity_radius = lua.create_function(move |_, (handle, radius): (Value, Value)| {
        let handle = value_slot.call::<i32>(handle)?;
        let radius = f32::from_bits(value_slot.call::<i32>(radius)? as u32);
        if let Some(world) = &write
            && entity(Some(world), handle)?.is_some()
        {
            world.set_entity_culling_radius(handle, radius);
            return Ok(1);
        }
        Ok(0)
    })?;
    raw.push((0xd3a1_83a3, entity_radius.clone()));
    globals.raw_set(
        "SetEntityDistanceCullingRadius",
        lua.create_function(move |_, args: (Value, Value)| entity_radius.call::<()>(args))?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x9f7f_8d36)?;
    let override_control_filter =
        lua.create_function(move |_, (handle, ignore): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let ignore = slot.call::<i32>(ignore)? as u8 != 0;
            let Some(world) = &write else { return Ok(0) };
            if handle == 0 {
                return Ok(0);
            }
            if !world.set_control_filter_override(handle, ignore) {
                return Err(Error::runtime(format!(
                    "native 000000009f7f8d36: Tried to access invalid entity: {handle}"
                )));
            }
            Ok(1)
        })?;
    let write = override_control_filter.clone();
    globals.raw_set(
        "SetEntityIgnoreRequestControlFilter",
        lua.create_function(move |_, (handle, ignore): (Value, Value)| {
            Ok(if write.call::<i32>((handle, ignore))? == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(0x7fed_cafe)
            })
        })?,
    )?;
    raw.push((0x9f7f_8d36, override_control_filter));

    let write = world.clone();
    let bucket_slot = scalar_argument(lua, 0xce51_ac2c)?;
    globals.raw_set(
        "SetRoutingBucketPopulationEnabled",
        lua.create_function(move |_, (bucket, enabled): (Value, Value)| {
            let bucket = bucket_slot.call::<i32>(bucket)?;
            let enabled = bucket_slot.call::<i32>(enabled)? != 0;
            if let Some(world) = &write
                && bucket >= 0
            {
                world.set_population(bucket, enabled);
            }
            Ok(())
        })?,
    )?;
    let write = world.clone();
    let bucket_slot = scalar_argument(lua, 0xa0f2_201f)?;
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "SetRoutingBucketEntityLockdownMode",
        lua.create_function(move |_, (bucket, mode): (Value, Value)| {
            let bucket = bucket_slot.call::<i32>(bucket)?;
            let mode = stringify
                .call::<Option<LuaString>>(mode)?
                .ok_or_else(|| invalid_argument(0xa0f2_201f, 1))?;
            if let Some(world) = &write {
                world.set_lockdown(bucket, c_string(&mode.as_bytes()));
            }
            Ok(())
        })?,
    )?;
    Ok(())
}
