use mlua::{Function, Lua, Table, Value};

use super::super::arguments::ScalarArgument;
use super::queries::{Queries, Reply};
use super::{VEHICLE_COLOURS, VEHICLE_EXTRA, VEHICLE_LIGHTS, VEHICLE_NEON, entity, int};
use crate::server::{ScriptEntity, ScriptWorld};

pub(super) fn register_lights(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<Function> {
    let read = world.clone();
    let slot = ScalarArgument::new(lua, VEHICLE_LIGHTS)?;
    let vehicle_lights = lua.create_function(move |_, handle: Value| {
        let handle = slot.word(handle)?;
        Ok(match entity(read.as_ref(), handle, &slot)? {
            Some(entity) => {
                let [lights, high_beams] = entity.flags.lights.map(i32::from);
                (1, Some(lights), Some(high_beams))
            }
            None => (0, None, None),
        })
    })?;
    let lights = vehicle_lights.clone();
    globals.raw_set(
        "GetVehicleLightsState",
        lua.create_function(move |_, handle: Value| {
            let (result, on, high): (i32, Option<i32>, Option<i32>) = lights.call(handle)?;
            let result = if result == 0 {
                Value::Boolean(false)
            } else {
                int(result)
            };
            Ok((result, on.unwrap_or_default(), high.unwrap_or_default()))
        })?,
    )?;
    Ok(vehicle_lights)
}

pub(super) fn register_colours_and_extras(
    queries: &Queries,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    for &(hash, name, arguments, query) in VEHICLE_COLOURS {
        let count = arguments.len() - 1;
        let missing = Reply::Outputs(None, count);
        let read_colour = queries.function(hash, missing, 1, move |world, [handle, _]| {
            let entity = world.script_entity(handle)?;
            Some(Reply::Outputs(Some(query(&entity)), count))
        })?;
        raw.push((i64::from(hash), read_colour));
        let missing = Reply::Integers([0; 3], count);
        queries.entity(name, hash, missing, move |entity| {
            Reply::Integers(query(entity), count)
        })?;
    }
    register_vehicle_light_queries(queries)
}

fn register_vehicle_light_queries(queries: &Queries) -> mlua::Result<()> {
    for (name, hash, query) in [
        (
            "GetVehicleNeonEnabled",
            VEHICLE_NEON,
            (|_, _| false) as fn(&ScriptEntity, i32) -> bool,
        ),
        ("IsVehicleExtraTurnedOn", VEHICLE_EXTRA, |vehicle, index| {
            let bit = 1u32.wrapping_shl(index.wrapping_add(1) as u32);
            vehicle.kind == 2 && u32::from(vehicle.appearance.disabled_extras) & bit == 0
        }),
    ] {
        queries.related(
            name,
            hash,
            Reply::Flag(false),
            2,
            move |_, entity, index| Some(Reply::Flag(query(entity, index))),
        )?;
    }
    Ok(())
}
