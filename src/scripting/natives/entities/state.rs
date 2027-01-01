use std::rc::Rc;

use mlua::{Lua, Table, Value};

use super::super::arguments::ScalarArgument;
use super::entity;
use super::queries::{Queries, Reply};
use crate::scripting::ScriptResources;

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

pub(super) fn register(queries: &Queries) -> mlua::Result<()> {
    let missing = Reply::Integer(0);
    queries.entity(
        "GetVehicleNumberPlateText",
        0xe852_2d58,
        Reply::Nothing,
        |entity| Reply::Plate(entity.appearance.plate),
    )?;
    queries.related(
        "GetEntityAttachedTo",
        0xfe15_89f9,
        missing,
        1,
        |world, entity, _| {
            let target = world.entity_for_object(entity.flags.attachment_target?)?;
            Some(Reply::Integer(target.handle))
        },
    )?;
    for (name, hash, only_dead) in [
        ("GetPedSourceOfDamage", 0x535d_b43f, false),
        ("GetPedSourceOfDeath", 0x84ad_f9eb, true),
    ] {
        queries.related(name, hash, missing, 1, move |world, entity, _| {
            if only_dead && entity.health.current > 0 {
                return None;
            }
            let source = world.entity_for_object(entity.health.damage_source)?;
            Some(Reply::Integer(source.handle))
        })?;
    }

    queries.related(
        "IsVehicleWindowIntact",
        0xac4e_f23d,
        Reply::Flag(false),
        2,
        |_, entity, index| {
            Some(Reply::Flag(
                entity.kind == 2
                    && (0..8).contains(&index)
                    && entity.flags.vehicle_damage.broken_windows & (1 << index) == 0,
            ))
        },
    )?;
    queries.related(
        "GetPedSpecificTaskType",
        0x7f45_63d3,
        missing,
        2,
        |_, entity, index| {
            Some(Reply::Integer(
                entity.ped_script_task().specific_type(index),
            ))
        },
    )?;
    queries.any_handle(
        "GetEntityCoords",
        0x1647_f1cb,
        Reply::Vector([0.0; 3]),
        |world, handle| world.entity_coordinates(handle).map(Reply::Vector),
    )?;
    queries.entity(
        "GetNetTypeFromEntity",
        0x23b2_a641,
        Reply::Integer(-1),
        |entity| Reply::Integer(i32::from(entity.wire_type)),
    )?;

    let Queries {
        lua,
        globals,
        world,
    } = *queries;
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
