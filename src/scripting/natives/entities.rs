use std::rc::Rc;

use mlua::{Function, Lua, Table, Value};

use super::arguments::ScalarArgument;
use crate::scripting::ScriptResources;
use crate::server::{ScriptEntity, ScriptWorld};

mod appearance;
mod creation;
mod lifecycle;
mod lookup;
mod occupants;
mod properties;
pub(super) mod queries;
mod radius;
mod routing;
mod state;

pub(super) const ENTITIES_IN_RADIUS: u32 = 0xdffb_a12f;
pub(super) const VEHICLE_LIGHTS: u32 = 0x7c27_8621;
pub(super) const VEHICLE_EXTRA: u32 = 0x0420_98b5;
pub(super) const VEHICLE_NEON: u32 = 0x684b_dbf2;
pub(super) const SET_CAN_SEE_PLAYER: u32 = 0x933e_ea4f;

type ColourQuery = fn(&ScriptEntity) -> [i32; 3];

pub(super) const VEHICLE_COLOURS: &[(u32, &str, &str, ColourQuery)] = &[
    (0x40d8_2d88, "GetVehicleColours", "nPP", |entity| {
        let [primary, secondary] = entity.appearance.paint.map(i32::from);
        [primary, secondary, 0]
    }),
    (0x80e4_659b, "GetVehicleExtraColours", "nPP", |entity| {
        let [pearl, wheel] = entity.appearance.extras.map(i32::from);
        [pearl, wheel, 0]
    }),
    (
        0x1c2b_9fef,
        "GetVehicleCustomPrimaryColour",
        "nPPP",
        |entity| {
            entity
                .appearance
                .primary_rgb
                .unwrap_or_default()
                .map(i32::from)
        },
    ),
    (
        0x3ff2_47a2,
        "GetVehicleCustomSecondaryColour",
        "nPPP",
        |entity| {
            entity
                .appearance
                .secondary_rgb
                .unwrap_or_default()
                .map(i32::from)
        },
    ),
    (0xccff_3b6e, "GetVehicleInteriorColour", "nP", |entity| {
        [i32::from(entity.appearance.interior), 0, 0]
    }),
    (0xa0db_d08d, "GetVehicleDashboardColour", "nP", |entity| {
        [i32::from(entity.appearance.dashboard), 0, 0]
    }),
    (0x7528_0015, "GetVehicleTyreSmokeColor", "nPPP", |entity| {
        entity.appearance.smoke.map(i32::from)
    }),
    (0xd931_9dcb, "GetVehicleNeonColour", "nPPP", |entity| {
        entity
            .appearance
            .neon
            .map_or([-1; 3], |rgb| rgb.map(i32::from))
    }),
];

fn entity(
    world: Option<&ScriptWorld>,
    handle: i32,
    native: &ScalarArgument,
) -> mlua::Result<Option<ScriptEntity>> {
    match (world, handle) {
        (Some(world), handle) if handle != 0 => world
            .script_entity(handle)
            .map(Some)
            .ok_or_else(|| native.invalid_entity(handle)),
        (None, handle) if handle != 0 => Err(native.invalid_entity(handle)),
        _ => Ok(None),
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resources: &Rc<ScriptResources>,
    resource: &str,
) -> mlua::Result<Vec<(i64, Function)>> {
    let world = &resources.world;

    let mut raw = vec![
        (
            i64::from(VEHICLE_LIGHTS),
            appearance::register_lights(lua, globals, world)?,
        ),
        (
            i64::from(ENTITIES_IN_RADIUS),
            radius::register(lua, globals, world)?,
        ),
    ];
    let queries = queries::Queries {
        lua,
        globals,
        world,
    };
    appearance::register_colours_and_extras(&queries, &mut raw)?;
    properties::register_integers(&queries)?;
    properties::register_flags(&queries)?;
    occupants::register(&queries)?;
    state::register_script(lua, globals, resources)?;
    properties::register_vectors_and_floats(&queries)?;
    state::register(&queries)?;
    lookup::register(&queries)?;
    routing::register(lua, globals, resources, &mut raw)?;
    lifecycle::register(lua, globals, world, &mut raw)?;
    creation::register(lua, globals, resources, resource, &mut raw)?;
    Ok(raw)
}

fn int(value: i32) -> Value {
    Value::Integer(i64::from(value))
}
