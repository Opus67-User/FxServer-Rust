use std::rc::Rc;

use mlua::{Lua, Table, Value};

use super::super::arguments::{ScalarArgument, c_string};
use super::super::vectors::Vector;
use super::entity;
use crate::scripting::ScriptResources;
use crate::server::ScriptWorld;

pub(super) fn register_script(
    lua: &Lua,
    globals: &Table,
    resources: &Rc<ScriptResources>,
) -> mlua::Result<()> {
    let registry = Rc::clone(resources);
    let slot = ScalarArgument::new(lua, 0xb7f7_0784)?;
    globals.raw_set(
        "GetEntityScript",
        lua.create_function(move |lua, handle: Value| {
            let handle = slot.word(handle)?;
            let script = entity(registry.world.as_ref(), handle, &slot)?
                .and_then(|entity| entity.flags.script_hash)
                .and_then(|hash| registry.name_for_script_hash(hash));
            script
                .map(|name| lua.create_string(name.as_bytes()))
                .transpose()
        })?,
    )?;
    Ok(())
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xe852_2d58)?;
    globals.raw_set(
        "GetVehicleNumberPlateText",
        lua.create_function(move |lua, handle: Value| {
            let handle = slot.word(handle)?;
            entity(read.as_ref(), handle, &slot)?
                .map(|entity| lua.create_string(c_string(&entity.appearance.plate)))
                .transpose()
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xfe15_89f9)?;
    globals.raw_set(
        "GetEntityAttachedTo",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            let target = entity(read.as_ref(), handle, &slot)?
                .and_then(|entity| entity.flags.attachment_target)
                .and_then(|object| read.as_ref()?.entity_for_object(object));
            Ok(target.map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, hash, only_dead) in [
        ("GetPedSourceOfDamage", 0x535d_b43f, false),
        ("GetPedSourceOfDeath", 0x84ad_f9eb, true),
    ] {
        let read = world.clone();
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.word(handle)?;
                let result = entity(read.as_ref(), handle, &slot)?
                    .filter(|entity| !only_dead || entity.health.current <= 0)
                    .and_then(|entity| {
                        read.as_ref()?
                            .entity_for_object(entity.health.damage_source)
                    });
                Ok(result.map_or(0, |entity| entity.handle))
            })?,
        )?;
    }

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xac4e_f23d)?;
    globals.raw_set(
        "IsVehicleWindowIntact",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.word(handle)?;
            let index = slot.word(index)?;
            let intact = entity(read.as_ref(), handle, &slot)?.is_some_and(|entity| {
                entity.kind == 2
                    && (0..8).contains(&index)
                    && entity.flags.vehicle_damage.broken_windows & (1 << index) == 0
            });
            Ok(if intact {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x7f45_63d3)?;
    globals.raw_set(
        "GetPedSpecificTaskType",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.word(handle)?;
            let index = slot.word(index)?;
            Ok(entity(read.as_ref(), handle, &slot)?
                .map_or(0, |entity| entity.ped_script_task().specific_type(index)))
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x48c8_0210)?;
    globals.raw_set(
        "IsVehicleTyreBurst",
        lua.create_function(
            move |_, (handle, index, completely): (Value, Value, Value)| {
                let handle = slot.word(handle)?;
                let index = slot.word(index)?;
                let completely = slot.word(completely)? != 0;
                let expected = if completely { 2 } else { 1 };
                let burst = entity(read.as_ref(), handle, &slot)?.is_some_and(|entity| {
                    !entity.health.tyres_fine
                        && usize::try_from(index)
                            .ok()
                            .and_then(|index| entity.health.tyres.get(index))
                            .is_some_and(|&status| status == expected)
                });
                Ok(if burst {
                    Value::Integer(1)
                } else {
                    Value::Boolean(false)
                })
            },
        )?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x1647_f1cb)?;
    globals.raw_set(
        "GetEntityCoords",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            let position = read
                .as_ref()
                .and_then(|world| world.entity_coordinates(handle))
                .unwrap_or_default();
            Ok(Vector::xyz(position))
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x23b2_a641)?;
    globals.raw_set(
        "GetNetTypeFromEntity",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            Ok(entity(read.as_ref(), handle, &slot)?
                .map_or(-1, |entity| i32::from(entity.wire_type)))
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xa273_060e)?;
    globals.raw_set(
        "GetVehicleType",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            Ok(
                match entity(read.as_ref(), handle, &slot)?.map(|entity| entity.net_type) {
                    Some(0) => Some("automobile"),
                    Some(1) => Some("bike"),
                    Some(2) => Some("boat"),
                    Some(4) => Some("heli"),
                    Some(9) => Some("plane"),
                    Some(10) => Some("submarine"),
                    Some(12) => Some("trailer"),
                    Some(13 | 30) => Some("train"),
                    _ => None,
                },
            )
        })?,
    )?;
    Ok(())
}
