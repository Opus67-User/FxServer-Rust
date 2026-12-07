use mlua::{Function, Lua, MultiValue, Table, Value};
use tokio::sync::mpsc;

use super::{arguments::scalar_argument, vectors::Vector};
use crate::server::{EntityRpc, EntityRpcOperation, ScriptWorld, ServerEvent};

pub(super) const PED_DECORATION_HASH: i64 = 0x7055_9ac7;

const FIRST_ENTITY_HANDLE: i32 = 0x2_0000;

#[derive(Clone, Copy)]
enum Binding {
    Coordinates,
    Heading,
    Rotation,
    Velocity,
    Freeze,
    PedDecoration,
    PedHairTint,
}

impl Binding {
    fn operation(self, words: [i32; 8]) -> Option<EntityRpcOperation> {
        let [_, x, y, z, a, b, c, d] = words;
        let floats = |values: [i32; 3]| {
            let floats = values.map(|word| f32::from_bits(word as u32));
            floats
                .iter()
                .all(|value| value.is_finite())
                .then_some(floats)
        };
        let boolean = |word| word as u8 != 0;
        Some(match self {
            Self::Coordinates => {
                EntityRpcOperation::Coordinates(floats([x, y, z])?, [a, b, c, d].map(boolean))
            }
            Self::Heading => EntityRpcOperation::Heading(floats([x, 0, 0])?[0]),
            Self::Rotation => EntityRpcOperation::Rotation(floats([x, y, z])?, a, boolean(b)),
            Self::Velocity => EntityRpcOperation::Velocity(floats([x, y, z])?),
            Self::Freeze => EntityRpcOperation::Freeze(boolean(x)),
            Self::PedDecoration => EntityRpcOperation::PedDecoration([x, y]),
            Self::PedHairTint => EntityRpcOperation::PedHairTint([x, y]),
        })
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    for (name, hash, binding, limit) in [
        ("SetEntityCoords", 0xdf70_b41b, Binding::Coordinates, 8),
        ("SetEntityHeading", 0xe0ff_064d, Binding::Heading, 2),
        ("SetEntityRotation", 0x0a34_5efe, Binding::Rotation, 6),
        ("SetEntityVelocity", 0xff5a_1988, Binding::Velocity, 4),
        ("FreezeEntityPosition", 0x65c1_6d57, Binding::Freeze, 2),
        (
            "AddPedDecorationFromHashes",
            PED_DECORATION_HASH as u32,
            Binding::PedDecoration,
            3,
        ),
        ("SetPedHairTint", 0xa23f_e32c, Binding::PedHairTint, 3),
    ] {
        let script_world = world.clone();
        let send = send.cloned();
        let scalar = scalar_argument(lua, hash)?;
        let mut function = lua.create_function(move |_, args: MultiValue| {
            let words = words(args, &scalar, limit)?;
            if let (Some(world), Some(send), Some(operation)) =
                (&script_world, &send, binding.operation(words))
                && let Some(handle) = entity_handle(world, words[0])
            {
                let _ = send.try_send(ServerEvent::EntityRpc(EntityRpc {
                    handle,
                    resource,
                    operation,
                }));
            }
            Ok(false)
        })?;
        match binding {
            Binding::PedDecoration => {
                raw.push((PED_DECORATION_HASH, function.clone()));
                function = lua
                    .load(
                        r#"
local dispatch = ...
local globals = _G
local function hash(value)
    if globals.type(value) == 'string' then
        return globals.GetHashKey(value)
    end
    return value
end
return function(ped, collection, overlay)
    return dispatch(ped, hash(collection), hash(overlay))
end
"#,
                    )
                    .set_name("AddPedDecorationFromHashes")
                    .call(function)?;
                globals.raw_set("ApplyPedOverlay", function.clone())?;
                globals.raw_set("SetPedDecoration", function.clone())?;
            }
            Binding::PedHairTint => globals.raw_set("SetPedHairColor", function.clone())?,
            _ => {}
        }
        globals.raw_set(name, function)?;
    }

    let world = world.clone();
    let send = send.cloned();
    let scalar = scalar_argument(lua, 0x6228_f159)?;
    let add_blip = lua.create_function(move |_, args: MultiValue| {
        let [x, y, z, width, height, ..] = words(args, &scalar, 5)?;
        let (Some(world), Some(send)) = (&world, &send) else {
            return Ok(0);
        };
        let Ok(permit) = send.try_reserve() else {
            return Ok(0);
        };
        let Some(token) = world.reserve_blip_token() else {
            return Ok(0);
        };
        permit.send(ServerEvent::CreateAreaBlip {
            resource,
            token,
            dimensions: [x, y, z, width, height],
        });
        Ok(token + 0x100_0000)
    })?;
    globals.raw_set("AddBlipForArea", add_blip.clone())?;
    globals.raw_set("N_0xce5d0e5e315db238", add_blip)?;
    Ok(())
}

fn entity_handle(world: &ScriptWorld, handle: i32) -> Option<i32> {
    if handle >= FIRST_ENTITY_HANDLE {
        Some(handle)
    } else {
        world.player_ped(u16::try_from(handle).ok()?)
    }
}

fn words(args: MultiValue, scalar: &Function, limit: usize) -> mlua::Result<[i32; 8]> {
    let mut output = [0; 8];
    let mut slots = output[..limit].iter_mut();
    for argument in args.into_iter().take(limit) {
        if slots.len() == 0 {
            break;
        }
        if let Value::UserData(data) = &argument
            && let Ok(vector) = data.borrow::<Vector>()
        {
            for (component, slot) in vector.components().zip(slots.by_ref()) {
                *slot = component.to_bits() as i32;
            }
        } else if let Some(slot) = slots.next() {
            *slot = scalar.call(argument)?;
        }
    }
    Ok(output)
}
