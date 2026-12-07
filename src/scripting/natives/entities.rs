use std::rc::Rc;

use mlua::{Error, Lua, LuaString, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    events::Events,
    players::player_id,
};
use crate::{
    hash::rage_hash,
    server::{OrphanMode, ScriptEntity, ScriptWorld, ServerEvent, SpawnKind},
};
use tokio::sync::mpsc;

fn entity(world: Option<&ScriptWorld>, handle: i32) -> mlua::Result<Option<ScriptEntity>> {
    match (world, handle) {
        (Some(world), handle) if handle != 0 => world
            .entity_for_handle(handle)
            .map(Some)
            .ok_or_else(|| Error::runtime(format!("Tried to access invalid entity: {handle}"))),
        _ => Ok(None),
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    events: &Rc<Events>,
    resource: &str,
    send: Option<mpsc::Sender<ServerEvent>>,
) -> mlua::Result<()> {
    for (name, hash, query) in [
        (
            "GetEntityType",
            0x0b1b_d08d,
            (|entity: ScriptEntity| i32::from(entity.kind)) as fn(ScriptEntity) -> i32,
        ),
        ("GetEntityOrphanMode", 0xd16e_a02f, |entity| {
            entity.orphan_mode as i32
        }),
        ("GetEntityRoutingBucket", 0xed4b_0486, |entity| {
            entity.bucket
        }),
        ("NetworkGetEntityOwner", 0x526f_ee31, |entity| {
            if entity.owner == 0 {
                -1
            } else {
                i32::from(entity.owner)
            }
        }),
        ("NetworkGetNetworkIdFromEntity", 0x9e35_dab6, |entity| {
            i32::from(entity.object_id)
        }),
    ] {
        let world = world.clone();
        let handle_slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = handle_slot.call::<i32>(handle)?;
                Ok(entity(world.as_ref(), handle)?.map_or(0, query))
            })?,
        )?;
    }

    let read = world.clone();
    let handle_slot = scalar_argument(lua, 0x3ac9_0869)?;
    globals.raw_set(
        "DoesEntityExist",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            Ok(read
                .as_ref()
                .and_then(|world| world.entity_for_handle(handle))
                .is_some())
        })?,
    )?;

    let read = world.clone();
    let id_slot = scalar_argument(lua, 0x5b91_2c3f)?;
    globals.raw_set(
        "NetworkGetEntityFromNetworkId",
        lua.create_function(move |_, id: Value| {
            let id = id_slot.call::<i32>(id)?;
            Ok(u16::try_from(id)
                .ok()
                .and_then(|id| read.as_ref()?.entity_for_object(id))
                .map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, query) in [
        (
            "GetPlayerPed",
            ScriptWorld::player_ped as fn(&ScriptWorld, u16) -> Option<i32>,
        ),
        ("GetPlayerRoutingBucket", ScriptWorld::player_bucket),
    ] {
        let read = world.clone();
        let stringify = string_argument(lua)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, id: Value| {
                let text = stringify.call::<Option<LuaString>>(id)?;
                Ok(text
                    .as_ref()
                    .and_then(|text| player_id(&text.as_bytes()))
                    .and_then(|id| query(read.as_ref()?, id))
                    .unwrap_or_default())
            })?,
        )?;
    }

    let write = world.clone();
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let bucket_slot = scalar_argument(lua, 0x6504_eb38)?;
    globals.raw_set(
        "SetPlayerRoutingBucket",
        lua.create_function(move |_, (id, bucket): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            let bucket = bucket_slot.call::<i32>(bucket)?;
            if let Some(text) = text
                && let Some(id) = player_id(&text.as_bytes())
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
    let value_slot = scalar_argument(lua, 0x635e_5289)?;
    globals.raw_set(
        "SetEntityRoutingBucket",
        lua.create_function(move |_, (handle, bucket): (Value, Value)| {
            let handle = value_slot.call::<i32>(handle)?;
            let bucket = value_slot.call::<i32>(bucket)?;
            let found = entity(write.as_ref(), handle)?;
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
    let radius_slot = scalar_argument(lua, 0x8a2f_bad4)?;
    globals.raw_set(
        "SetPlayerCullingRadius",
        lua.create_function(move |_, (id, radius): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            let radius = f32::from_bits(radius_slot.call::<i32>(radius)? as u32);
            if let Some(text) = text
                && let Some(id) = player_id(&text.as_bytes())
                && let Some(world) = &write
            {
                world.set_player_culling_radius(id, radius);
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let value_slot = scalar_argument(lua, 0xd3a1_83a3)?;
    globals.raw_set(
        "SetEntityDistanceCullingRadius",
        lua.create_function(move |_, (handle, radius): (Value, Value)| {
            let handle = value_slot.call::<i32>(handle)?;
            let radius = f32::from_bits(value_slot.call::<i32>(radius)? as u32);
            if let Some(world) = &write
                && entity(Some(world), handle)?.is_some()
            {
                world.set_entity_culling_radius(handle, radius);
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let bucket_slot = scalar_argument(lua, 0xce51_ac2c)?;
    globals.raw_set(
        "SetRoutingBucketPopulationEnabled",
        lua.create_function(move |_, (bucket, enabled): (Value, Value)| {
            let bucket = bucket_slot.call::<i32>(bucket)?;
            let enabled = bucket_slot.call::<i32>(enabled)? != 0;
            if let Some(world) = &write
                && bucket >= 0
            {
                world.set_population(bucket, enabled);
            }
            Ok(())
        })?,
    )?;
    let write = world.clone();
    let handle_slot = scalar_argument(lua, 0xfaa3_d236)?;
    globals.raw_set(
        "DeleteEntity",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            if entity(write.as_ref(), handle)?.is_some()
                && let Some(world) = &write
            {
                world.delete_entity(handle);
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x489e_9162)?;
    globals.raw_set(
        "SetEntityOrphanMode",
        lua.create_function(move |_, (handle, mode): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let mode = slot.call::<i32>(mode)?;
            if handle != 0 && let Some(world) = &write {
                entity(Some(world), handle)?;
                let policy = OrphanMode::from_raw(mode).ok_or_else(|| {
                    Error::runtime(format!(
                        "Tried to set entities ({handle}) orphan mode to an invalid orphan mode: {mode}"
                    ))
                })?;
                world.set_entity_orphan_mode(handle, policy);
            }
            Ok(())
        })?,
    )?;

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
    super::entity_rpc::register(lua, globals, world, resource, send.as_ref())?;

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
                let Some((token, handle, target)) = world.reserve_vehicle([x, y]) else {
                    return Ok(0);
                };
                if send
                    .try_send(ServerEvent::CreateVehicle {
                        target,
                        resource,
                        token,
                        model,
                        transform,
                        networked,
                        mission,
                    })
                    .is_err()
                {
                    world.release_vehicle(token);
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

fn int(value: i32) -> Value {
    Value::Integer(i64::from(value))
}
