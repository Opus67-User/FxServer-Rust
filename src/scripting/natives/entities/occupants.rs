use mlua::{Lua, Table, Value};

use super::super::arguments::ScalarArgument;
use super::entity;
use crate::server::{ScriptEntity, ScriptWorld};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    for (name, hash, carriage) in [
        (
            "GetTrainBackwardCarriage",
            0x0456_e34a,
            (|entity: ScriptEntity| {
                let train = entity.train?;
                (!train.is_caboose).then_some(train.backward)
            }) as fn(ScriptEntity) -> Option<u16>,
        ),
        ("GetTrainCarriageEngine", 0x0950_70fa, |entity| {
            entity.train.map(|train| train.engine)
        }),
        ("GetTrainForwardCarriage", 0x24dc_88d9, |entity| {
            let train = entity.train?;
            (!train.is_engine).then_some(train.forward)
        }),
    ] {
        let world = world.clone();
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.word(handle)?;
                let linked = entity(world.as_ref(), handle, &slot)?
                    .and_then(carriage)
                    .and_then(|id| world.as_ref()?.entity_for_object(id));
                Ok(linked.map_or(0, |entity| entity.handle))
            })?,
        )?;
    }

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xafe9_2319)?;
    globals.raw_set(
        "GetVehiclePedIsIn",
        lua.create_function(move |_, (handle, last): (Value, Value)| {
            let handle = slot.word(handle)?;
            let last = slot.word(last)? != 0;
            Ok(entity(read.as_ref(), handle, &slot)?
                .and_then(|ped| read.as_ref()?.ped_vehicle(ped, last))
                .unwrap_or_default())
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0xdd31_ec4e)?;
    globals.raw_set(
        "GetMount",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            Ok(entity(read.as_ref(), handle, &slot)?
                .and_then(|ped| read.as_ref()?.mount(ped))
                .unwrap_or_default())
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x57b7_8c17)?;
    globals.raw_set(
        "GetSeatPedIsUsing",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            Ok(entity(read.as_ref(), handle, &slot)?.map_or(0, |ped| {
                ped.vehicle_seat().or(ped.mount_seat()).unwrap_or(-3)
            }))
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x3b01_71ee)?;
    globals.raw_set(
        "IsPedInAnyVehicle",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            Ok(
                match entity(read.as_ref(), handle, &slot)?.and_then(ScriptEntity::vehicle_seat) {
                    Some(_) => Value::Integer(1),
                    None => Value::Boolean(false),
                },
            )
        })?,
    )?;

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x7da6_bc83)?;
    globals.raw_set(
        "IsPedInVehicle",
        lua.create_function(move |_, (handle, vehicle): (Value, Value)| {
            let handle = slot.word(handle)?;
            let vehicle = slot.word(vehicle)?;
            let current = entity(read.as_ref(), handle, &slot)?
                .and_then(|ped| read.as_ref()?.ped_vehicle(ped, false));
            Ok(if current == Some(vehicle) {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    for (name, hash, last) in [
        ("GetPedInVehicleSeat", 0x388f_de9a, false),
        ("GetLastPedInVehicleSeat", 0xf7c6_792d, true),
    ] {
        let read = world.clone();
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, (handle, seat): (Value, Value)| {
                let handle = slot.word(handle)?;
                let seat = slot.word(seat)?;
                let seat = seat.checked_add(2).and_then(|seat| u8::try_from(seat).ok());
                let occupant = entity(read.as_ref(), handle, &slot)?
                    .and_then(|vehicle| read.as_ref()?.seat_ped(vehicle, seat?, last));
                Ok(occupant.unwrap_or_default())
            })?,
        )?;
    }

    let read = world.clone();
    let slot = ScalarArgument::new(lua, 0x6e35_c49c)?;
    globals.raw_set(
        "GetVehicleDoorStatus",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.word(handle)?;
            let index = if index.is_nil() {
                -1
            } else {
                slot.word(index)?
            };
            let position = entity(read.as_ref(), handle, &slot)?
                .filter(|entity| entity.flags.doors.open != 0)
                .and_then(|entity| entity.flags.doors.positions.get(index as usize).copied())
                .unwrap_or_default();
            Ok(i32::from(position))
        })?,
    )?;
    Ok(())
}
