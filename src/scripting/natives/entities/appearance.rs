use mlua::{Function, Lua, MultiValue, Table, Value};

use super::super::arguments::ScalarArgument;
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
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    for &(hash, name, arguments, query) in VEHICLE_COLOURS {
        let read = world.clone();
        let slot = ScalarArgument::new(lua, hash)?;
        let count = arguments.len() - 1;
        let read_colour = lua.create_function(move |_, handle: Value| {
            let handle = slot.word(handle)?;
            let colour = entity(read.as_ref(), handle, &slot)?.map(query);
            let mut values = MultiValue::new();
            values.push_back(int(i32::from(colour.is_some())));
            for index in 0..count {
                values.push_back(colour.map_or(Value::Nil, |values| int(values[index])));
            }
            Ok(values)
        })?;
        let named = read_colour.clone();
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let mut values = named.call::<MultiValue>(handle)?;
                values.pop_front();
                for value in values.iter_mut() {
                    if value.is_nil() {
                        *value = int(0);
                    }
                }
                Ok(values)
            })?,
        )?;
        raw.push((i64::from(hash), read_colour));
    }
    register_vehicle_light_queries(lua, globals, world.as_ref())?;
    Ok(())
}

fn register_vehicle_light_queries(
    lua: &Lua,
    globals: &Table,
    world: Option<&ScriptWorld>,
) -> mlua::Result<()> {
    for (name, hash, query) in [
        (
            "GetVehicleNeonEnabled",
            VEHICLE_NEON,
            (|_, _| false) as fn(ScriptEntity, i32) -> bool,
        ),
        ("IsVehicleExtraTurnedOn", VEHICLE_EXTRA, |vehicle, index| {
            let bit = 1u32.wrapping_shl(index.wrapping_add(1) as u32);
            vehicle.kind == 2 && u32::from(vehicle.appearance.disabled_extras) & bit == 0
        }),
    ] {
        let read = world.cloned();
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, (handle, index): (Value, Value)| {
                let handle = slot.word(handle)?;
                let index = slot.word(index)?;
                let enabled = entity(read.as_ref(), handle, &slot)?
                    .is_some_and(|entity| query(entity, index));
                Ok(if enabled {
                    int(1)
                } else {
                    Value::Boolean(false)
                })
            })?,
        )?;
    }
    Ok(())
}
