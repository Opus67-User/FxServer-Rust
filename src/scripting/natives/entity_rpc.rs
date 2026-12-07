use mlua::{Function, Lua, MultiValue, Table, Value};
use tokio::sync::mpsc;

use super::{arguments::scalar_argument, vectors::Vector};
use crate::server::{EntityRpc, EntityRpcOperation, ScriptWorld, ServerEvent};

const FIRST_ENTITY_HANDLE: i32 = 0x2_0000;

#[derive(Clone, Copy)]
enum Binding {
    Coordinates,
    Heading,
    Rotation,
    Velocity,
    Freeze,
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
        })
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
) -> mlua::Result<()> {
    for (name, hash, binding, limit) in [
        ("SetEntityCoords", 0xdf70_b41b, Binding::Coordinates, 8),
        ("SetEntityHeading", 0xe0ff_064d, Binding::Heading, 2),
        ("SetEntityRotation", 0x0a34_5efe, Binding::Rotation, 6),
        ("SetEntityVelocity", 0xff5a_1988, Binding::Velocity, 4),
        ("FreezeEntityPosition", 0x65c1_6d57, Binding::Freeze, 2),
    ] {
        let world = world.clone();
        let send = send.cloned();
        let scalar = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, args: MultiValue| {
                let words = words(args, &scalar, limit)?;
                if let (Some(world), Some(send), Some(operation)) =
                    (&world, &send, binding.operation(words))
                    && let Some(handle) = entity_handle(world, words[0])
                {
                    let _ = send.try_send(ServerEvent::EntityRpc(EntityRpc {
                        handle,
                        resource,
                        operation,
                    }));
                }
                Ok(false)
            })?,
        )?;
    }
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
