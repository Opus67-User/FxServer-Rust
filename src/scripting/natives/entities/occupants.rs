use mlua::Value;

use super::super::arguments::ScalarArgument;
use super::entity;
use super::queries::{Queries, Reply};
use crate::server::ScriptEntity;

pub(super) fn register(queries: &Queries) -> mlua::Result<()> {
    for (name, hash, carriage) in [
        (
            "GetTrainBackwardCarriage",
            0x0456_e34a,
            (|entity: &ScriptEntity| {
                let train = entity.train?;
                (!train.is_caboose).then_some(train.backward)
            }) as fn(&ScriptEntity) -> Option<u16>,
        ),
        ("GetTrainCarriageEngine", 0x0950_70fa, |entity| {
            entity.train.map(|train| train.engine)
        }),
        ("GetTrainForwardCarriage", 0x24dc_88d9, |entity| {
            let train = entity.train?;
            (!train.is_engine).then_some(train.forward)
        }),
    ] {
        queries.related(name, hash, Reply::Integer(0), 1, move |world, entity, _| {
            let linked = world.entity_for_object(carriage(entity)?)?;
            Some(Reply::Integer(linked.handle))
        })?;
    }

    let missing = Reply::Integer(0);
    queries.related(
        "GetVehiclePedIsIn",
        0xafe9_2319,
        missing,
        2,
        |world, ped, last| world.ped_vehicle(*ped, last != 0).map(Reply::Integer),
    )?;
    queries.related("GetMount", 0xdd31_ec4e, missing, 1, |world, ped, _| {
        world.mount(*ped).map(Reply::Integer)
    })?;
    queries.entity("GetSeatPedIsUsing", 0x57b7_8c17, missing, |ped| {
        Reply::Integer(ped.vehicle_seat().or(ped.mount_seat()).unwrap_or(-3))
    })?;
    queries.entity(
        "IsPedInAnyVehicle",
        0x3b01_71ee,
        Reply::Flag(false),
        |ped| Reply::Flag(ped.vehicle_seat().is_some()),
    )?;
    queries.related(
        "IsPedInVehicle",
        0x7da6_bc83,
        Reply::Flag(false),
        2,
        |world, ped, vehicle| Some(Reply::Flag(world.ped_vehicle(*ped, false) == Some(vehicle))),
    )?;
    for (name, hash, last) in [
        ("GetPedInVehicleSeat", 0x388f_de9a, false),
        ("GetLastPedInVehicleSeat", 0xf7c6_792d, true),
    ] {
        queries.related(name, hash, missing, 2, move |world, vehicle, seat| {
            let seat = u8::try_from(seat.checked_add(2)?).ok()?;
            world.seat_ped(*vehicle, seat, last).map(Reply::Integer)
        })?;
    }

    let Queries {
        lua,
        globals,
        world,
    } = *queries;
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
