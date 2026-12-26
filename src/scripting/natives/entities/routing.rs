use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};

use super::super::arguments::{
    ScalarArgument, c_string, convert_string, required_string, string_argument,
};
use super::super::players::player_id;
use super::{SET_PLAYER_CAN_SEE_HASH, entity, int};
use crate::scripting::ScriptResources;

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
    let bucket_slot = ScalarArgument::new(lua, 0x6504_eb38)?;
    globals.raw_set(
        "SetPlayerRoutingBucket",
        lua.create_function(move |_, (id, bucket): (Value, Value)| {
            let text = convert_string(&stringify, id, 0x6504_eb38, 0)?;
            let bucket = bucket_slot.word(bucket)?;
            if let Some(id) = player_id(&text.as_bytes())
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
    let value_slot = ScalarArgument::new(lua, 0x635e_5289)?;
    globals.raw_set(
        "SetEntityRoutingBucket",
        lua.create_function(move |_, (handle, bucket): (Value, Value)| {
            let handle = value_slot.word(handle)?;
            let bucket = value_slot.word(bucket)?;
            let found = entity(write.as_ref(), handle, &value_slot)?;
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
    let stringify = string_argument(lua)?;
    let visible_slot = ScalarArgument::new(lua, SET_PLAYER_CAN_SEE_HASH)?;
    globals.raw_set(
        "SetPlayerCanSeeOtherPlayer",
        lua.create_function(
            move |_, (target, observer, visible): (Value, Value, Value)| {
                let target = convert_string(&stringify, target, SET_PLAYER_CAN_SEE_HASH, 0)?;
                let observer = convert_string(&stringify, observer, SET_PLAYER_CAN_SEE_HASH, 1)?;
                let visible = visible_slot.word(visible)? as u8 != 0;
                if let Some(world) = &write
                    && let Some(target) = player_id(&target.as_bytes())
                    && let Some(observer) = player_id(&observer.as_bytes())
                {
                    world.set_player_revealed(target, observer, visible);
                }
                Ok(())
            },
        )?,
    )?;

    let write = world.clone();
    let radius_slot = ScalarArgument::new(lua, 0x8a2f_bad4)?;
    let player_radius =
        lua.create_function(move |_, (id, radius): (Option<LuaString>, Value)| {
            let radius = f32::from_bits(radius_slot.word(radius)? as u32);
            let id = required_string(id, 0x8a2f_bad4, 0)?;
            let Some(id) = player_id(&id.as_bytes()) else {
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
    let value_slot = ScalarArgument::new(lua, 0xd3a1_83a3)?;
    let entity_radius = lua.create_function(move |_, (handle, radius): (Value, Value)| {
        let handle = value_slot.word(handle)?;
        let radius = f32::from_bits(value_slot.word(radius)? as u32);
        if entity(write.as_ref(), handle, &value_slot)?.is_some()
            && let Some(world) = &write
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
    let slot = ScalarArgument::new(lua, 0x9f7f_8d36)?;
    let override_control_filter =
        lua.create_function(move |_, (handle, ignore): (Value, Value)| {
            let handle = slot.word(handle)?;
            let ignore = slot.word(ignore)? as u8 != 0;
            if handle == 0 {
                return Ok(0);
            }
            let known = write
                .as_ref()
                .is_some_and(|world| world.set_control_filter_override(handle, ignore));
            if !known {
                return Err(slot.invalid_entity(handle));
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
    let bucket_slot = ScalarArgument::new(lua, 0xce51_ac2c)?;
    globals.raw_set(
        "SetRoutingBucketPopulationEnabled",
        lua.create_function(move |_, (bucket, enabled): (Value, Value)| {
            let bucket = bucket_slot.word(bucket)?;
            let enabled = bucket_slot.word(enabled)? != 0;
            if let Some(world) = &write
                && bucket >= 0
            {
                world.set_population(bucket, enabled);
            }
            Ok(())
        })?,
    )?;
    let write = world.clone();
    let bucket_slot = ScalarArgument::new(lua, 0xa0f2_201f)?;
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "SetRoutingBucketEntityLockdownMode",
        lua.create_function(move |_, (bucket, mode): (Value, Value)| {
            let bucket = bucket_slot.word(bucket)?;
            let mode = convert_string(&stringify, mode, 0xa0f2_201f, 1)?;
            if let Some(world) = &write {
                world.set_lockdown(bucket, c_string(&mode.as_bytes()));
            }
            Ok(())
        })?,
    )?;
    Ok(())
}
