use mlua::{Error, Function, Lua, LuaString, Table, Value};

use super::super::arguments::{c_string, scalar_argument, string_argument};
use crate::hash::rage_hash;
use crate::scripting::ScriptResources;
use crate::server::{ServerEvent, SpawnKind};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resources: &ScriptResources,
    resource: &str,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    let world = &resources.world;
    let send = resources.server_events.clone();
    let resource = rage_hash(resource.bytes().map(|byte| byte.to_ascii_lowercase()));
    let write = world.clone();
    let model_slot = scalar_argument(lua, 0x6ae5_1d4b)?;
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "CreateVehicleServerSetter",
        lua.create_function(
            move |_,
                  (model, kind, x, y, z, heading): (
                Value,
                Value,
                Option<f32>,
                Option<f32>,
                Option<f32>,
                Option<f32>,
            )| {
                let model = model_hash(&model_slot, model)?;
                let kind = stringify.call::<Option<LuaString>>(kind)?.ok_or_else(|| {
                    Error::runtime("native 000000006ae51d4b: Argument at index 1 was null.")
                })?;
                let kind_bytes = kind.as_bytes();
                let kind = c_string(&kind_bytes);
                let kind = match kind {
                    b"automobile" => SpawnKind::Automobile,
                    b"bike" => SpawnKind::Bike,
                    b"boat" => SpawnKind::Boat,
                    b"heli" => SpawnKind::Helicopter,
                    b"plane" => SpawnKind::Plane,
                    b"submarine" => SpawnKind::Submarine,
                    b"trailer" => SpawnKind::Trailer,
                    b"train" => SpawnKind::Train,
                    other => {
                        let name = String::from_utf8_lossy(other);
                        return Err(Error::runtime(format!(
                            "CREATE_VEHICLE_SERVER_SETTER: Invalid entity type {name}"
                        )));
                    }
                };
                let transform = [
                    x.unwrap_or_default(),
                    y.unwrap_or_default(),
                    z.unwrap_or_default(),
                    heading.unwrap_or_default(),
                ];
                Ok(write
                    .as_ref()
                    .and_then(|world| world.spawn(model, kind, transform, resource))
                    .unwrap_or(0))
            },
        )?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x5804_0420)?;
    globals.raw_set(
        "CreateObjectNoOffset",
        lua.create_function(
            move |_,
                  (model, x, y, z, _, _, dynamic): (
                Value,
                Option<f32>,
                Option<f32>,
                Option<f32>,
                Value,
                Value,
                Value,
            )| {
                let model = model_hash(&slot, model)?;
                let transform = [
                    x.unwrap_or_default(),
                    y.unwrap_or_default(),
                    z.unwrap_or_default(),
                    0.0,
                ];
                let dynamic = slot.call::<i32>(dynamic)? != 0;
                let kind = SpawnKind::Object { dynamic };
                Ok(write
                    .as_ref()
                    .and_then(|world| world.spawn(model, kind, transform, resource))
                    .unwrap_or(0))
            },
        )?,
    )?;
    super::super::entity_rpc::register(lua, globals, world, resource, send.as_ref(), raw)?;
    super::super::blips::register(lua, globals, world, resource, send.as_ref(), raw)?;
    super::super::entity_creation::register(lua, globals, world, resource, send.as_ref(), raw)?;

    let world = world.clone();
    let slot = scalar_argument(lua, 0xdd75_460a)?;
    globals.raw_set(
        "CreateVehicle",
        lua.create_function(
            move |_,
                  (model, x, y, z, heading, networked, mission): (
                Value,
                f32,
                f32,
                f32,
                f32,
                Value,
                Value,
            )| {
                let (Some(world), Some(send)) = (&world, &send) else {
                    return Ok(0);
                };
                let transform = [x, y, z, heading];
                if !transform.iter().all(|coordinate| coordinate.is_finite()) {
                    return Ok(0);
                }
                let model = model_hash(&slot, model)?;
                let networked = slot.call::<i32>(networked)? != 0;
                let mission = slot.call::<i32>(mission)? != 0;
                let Some((token, handle, target)) = world.reserve_vehicle([x, y, z]) else {
                    return Ok(0);
                };
                if send
                    .try_send(ServerEvent::CreateEntity(
                        crate::server::EntityCreationRpc {
                            target: Some(target),
                            resource,
                            token,
                            model,
                            operation: crate::server::EntityCreation::Vehicle {
                                transform,
                                flags: [networked, mission],
                            },
                        },
                    ))
                    .is_err()
                {
                    world.release_creation(token);
                    return Ok(0);
                }
                Ok(handle)
            },
        )?,
    )?;
    Ok(())
}

fn model_hash(slot: &mlua::Function, model: Value) -> mlua::Result<u32> {
    Ok(match model {
        Value::String(name) => rage_hash(
            name.as_bytes()
                .iter()
                .copied()
                .map(|byte| byte.to_ascii_lowercase()),
        ),
        other => slot.call::<i32>(other)? as u32,
    })
}
