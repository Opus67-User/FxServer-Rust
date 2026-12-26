use mlua::{Error, Function, Lua, LuaString, Table};

use super::super::arguments::{c_string, required_string};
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
    let server_vehicle = lua.create_function(
        move |_, (model, kind, x, y, z, heading): (u32, Option<LuaString>, f32, f32, f32, f32)| {
            let kind = required_string(kind, 0x6ae5_1d4b, 1)?;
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
                        "native 000000006ae51d4b: CREATE_VEHICLE_SERVER_SETTER: Invalid entity type {name}"
                    )));
                }
            };
            let transform = [x, y, z, heading];
            Ok(write
                .as_ref()
                .and_then(|world| world.spawn(model, kind, transform, resource))
                .unwrap_or(0))
        },
    )?;
    raw.push((0x6ae5_1d4b, server_vehicle));

    let write = world.clone();
    let object = lua.create_function(
        move |_, (model, x, y, z, _, _, dynamic): (u32, f32, f32, f32, u32, u32, u32)| {
            let transform = [x, y, z, 0.0];
            let dynamic = dynamic != 0;
            let kind = SpawnKind::Object { dynamic };
            Ok(write
                .as_ref()
                .and_then(|world| world.spawn(model, kind, transform, resource))
                .unwrap_or(0))
        },
    )?;
    raw.push((0x5804_0420, object));
    super::super::entity_rpc::register(lua, globals, world, resource, send.as_ref(), raw)?;
    super::super::blips::register(lua, globals, world, resource, send.as_ref(), raw)?;
    super::super::entity_creation::register(lua, world, resource, send.as_ref(), raw)?;

    let world = world.clone();
    let vehicle = lua.create_function(
        move |_,
              (model, x, y, z, heading, networked, mission): (
            u32,
            f32,
            f32,
            f32,
            f32,
            u32,
            u32,
        )| {
            let (Some(world), Some(send)) = (&world, &send) else {
                return Ok(0);
            };
            let transform = [x, y, z, heading];
            if !transform.iter().all(|coordinate| coordinate.is_finite()) {
                return Ok(0);
            }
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
                            flags: [networked != 0, mission != 0],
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
    )?;
    raw.push((0xdd75_460a, vehicle));
    Ok(())
}
