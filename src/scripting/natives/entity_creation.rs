use mlua::{Function, Lua, MultiValue, Table};
use tokio::sync::mpsc;

use super::{
    arguments::scalar_argument,
    entity_rpc::{entity_handle, words},
};
use crate::server::{EntityCreation, EntityCreationRpc, ScriptWorld, ServerEvent, SpawnKind};

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    let objects = world.clone();
    let object_events = send.cloned();
    let scalar = scalar_argument(lua, 0x2f7a_a05c)?;
    let object = lua.create_function(move |_, args: MultiValue| {
        let [model, x, y, z, networked, mission, door, ..] = words(args, &scalar, 7)?;
        let (Some(world), Some(send)) = (&objects, &object_events) else {
            return Ok(0);
        };
        let Ok(permit) = send.try_reserve() else {
            return Ok(0);
        };
        let position = [x, y, z].map(|word| f32::from_bits(word as u32));
        let Some((token, handle, target)) = world.reserve_object(position) else {
            return Ok(0);
        };
        permit.send(ServerEvent::CreateEntity(EntityCreationRpc {
            resource,
            target,
            token,
            model: model as u32,
            operation: EntityCreation::Object {
                position: [x, y, z],
                flags: [networked, mission, door].map(|word| word as u8 != 0),
            },
        }));
        Ok(handle)
    })?;
    global_with_model(lua, globals, "CreateObject", object.clone(), 1)?;
    raw.push((0x2f7a_a05c, object));

    let peds = world.clone();
    let scalar = scalar_argument(lua, 0x0389_ef71)?;
    let ped = lua.create_function(move |_, args: MultiValue| {
        let [_, model, x, y, z, heading, ..] = words(args, &scalar, 8)?;
        let transform = [x, y, z, heading].map(|word| f32::from_bits(word as u32));
        Ok(peds
            .as_ref()
            .and_then(|world| world.spawn(model as u32, SpawnKind::Ped, transform, resource))
            .unwrap_or(0))
    })?;
    global_with_model(lua, globals, "CreatePed", ped.clone(), 2)?;
    raw.push((0x0389_ef71, ped));

    let vehicles = world.clone();
    let vehicle_events = send.cloned();
    let scalar = scalar_argument(lua, 0x3000_f092)?;
    let inside = lua.create_function(move |_, args: MultiValue| {
        let [vehicle, ped_type, model, seat, networked, host, ..] = words(args, &scalar, 6)?;
        let (Some(world), Some(send)) = (&vehicles, &vehicle_events) else {
            return Ok(0);
        };
        let Some(vehicle) =
            entity_handle(world, vehicle).and_then(|handle| world.rpc_entity_argument(handle))
        else {
            return Ok(0);
        };
        let Ok(permit) = send.try_reserve() else {
            return Ok(0);
        };
        let Some((token, handle, target)) = world.reserve_ped_rpc() else {
            return Ok(0);
        };
        permit.send(ServerEvent::CreateEntity(EntityCreationRpc {
            resource,
            target,
            token,
            model: model as u32,
            operation: EntityCreation::PedInsideVehicle {
                vehicle,
                ped_type,
                seat,
                flags: [networked, host].map(|word| word as u8 != 0),
            },
        }));
        Ok(handle)
    })?;
    global_with_model(lua, globals, "CreatePedInsideVehicle", inside.clone(), 3)?;
    raw.push((0x3000_f092, inside));
    Ok(())
}

fn global_with_model(
    lua: &Lua,
    globals: &Table,
    name: &str,
    handler: Function,
    model_index: usize,
) -> mlua::Result<()> {
    let wrapper = lua
        .load(
            r#"
local call, position, hash = ...
local kind = type
local function model(value)
    if kind(value) == 'string' then return hash(value) end
    return value
end
if position == 1 then
    return function(name, ...) return call(model(name), ...) end
elseif position == 2 then
    return function(pedType, name, ...) return call(pedType, model(name), ...) end
else
    return function(vehicle, pedType, name, ...) return call(vehicle, pedType, model(name), ...) end
end
"#,
        )
        .set_name(name)
        .call::<Function>((
            handler,
            model_index,
            globals.raw_get::<Function>("GetHashKey")?,
        ))?;
    globals.raw_set(name, wrapper)
}
