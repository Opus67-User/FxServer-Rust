use mlua::{Function, Lua, MultiValue, Table, Value};
use tokio::sync::mpsc;

use super::{
    arguments::ScalarArgument,
    entity_rpc::{MAX_RPC_WORDS, entity_handle, words},
};
use crate::server::{BLIP_HANDLE_BASE, BlipOperation, BlipRpc, ScriptWorld, ServerEvent};

#[derive(Clone, Copy)]
enum Creation {
    Area,
    Coordinate,
    Entity,
    Radius,
}

impl Creation {
    fn arguments(self) -> usize {
        match self {
            Self::Area => 5,
            Self::Coordinate => 3,
            Self::Entity => 1,
            Self::Radius => 4,
        }
    }

    fn operation(
        self,
        world: &ScriptWorld,
        [x, y, z, a, b, ..]: [i32; MAX_RPC_WORDS],
    ) -> Option<BlipOperation> {
        Some(match self {
            Self::Area => BlipOperation::Area([x, y, z, a, b]),
            Self::Coordinate => BlipOperation::Coordinate([x, y, z]),
            Self::Entity => {
                let handle = entity_handle(world, x)?;
                BlipOperation::Entity {
                    handle,
                    context: world.blip_entity_context(handle)?,
                }
            }
            Self::Radius => BlipOperation::Radius([x, y, z, a]),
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
    for (name, hash, creation) in [
        ("AddBlipForArea", 0x6228_f159, Creation::Area),
        ("AddBlipForCoord", 0xc6f4_3d0e, Creation::Coordinate),
        ("AddBlipForEntity", 0x3082_2554, Creation::Entity),
        ("AddBlipForRadius", 0x4626_756c, Creation::Radius),
    ] {
        let world = world.clone();
        let send = send.cloned();
        let scalar = ScalarArgument::new(lua, hash)?;
        let add = lua.create_function(move |_, args: MultiValue| {
            let arguments = words(args, &scalar, creation.arguments())?;
            let (Some(world), Some(send)) = (&world, &send) else {
                return Ok(0);
            };
            let Some(operation) = creation.operation(world, arguments) else {
                return Ok(0);
            };
            world.flush_blip_removals(send);
            let Ok(permit) = send.try_reserve() else {
                return Ok(0);
            };
            let Some(token) = world.reserve_blip_token() else {
                return Ok(0);
            };
            permit.send(ServerEvent::Blip(BlipRpc {
                resource,
                token,
                operation,
            }));
            Ok(token + BLIP_HANDLE_BASE)
        })?;
        globals.raw_set(name, &add)?;
        if matches!(creation, Creation::Area) {
            globals.raw_set("N_0xce5d0e5e315db238", add)?;
        }
    }

    let sprite_world = world.clone();
    let scalar = ScalarArgument::new(lua, 0x72ff_2e73)?;
    globals.raw_set(
        "GetBlipSprite",
        lua.create_function(move |_, argument: Value| {
            let token = token(scalar.word(argument)?);
            Ok(sprite_world
                .as_ref()
                .map_or(0, |world| world.blip_sprite(token)))
        })?,
    )?;

    let sprite_world = world.clone();
    let sprite_send = send.cloned();
    let scalar = ScalarArgument::new(lua, 0x8dbb_b0b9)?;
    globals.raw_set(
        "SetBlipSprite",
        lua.create_function(move |_, args: MultiValue| {
            let [handle, sprite, ..] = words(args, &scalar, 2)?;
            if let (Some(world), Some(send)) = (&sprite_world, &sprite_send)
                && let Ok(permit) = send.try_reserve()
            {
                let token = token(handle);
                world.set_blip_sprite(token, sprite);
                permit.send(ServerEvent::Blip(BlipRpc {
                    resource,
                    token,
                    operation: BlipOperation::Sprite(sprite),
                }));
            }
            Ok(false)
        })?,
    )?;

    let world = world.clone();
    let send = send.cloned();
    let remove = lua.create_function(move |_, handle: i64| {
        if let (Some(world), Some(send)) = (&world, &send) {
            let token = token(handle as i32);
            if world.queue_blip_removal(resource, token) {
                world.flush_blip_removals(send);
            } else {
                let _ = send.try_send(ServerEvent::Blip(BlipRpc {
                    resource,
                    token,
                    operation: BlipOperation::Remove,
                }));
            }
        }
        Ok(handle as i32)
    })?;
    let named = crate::scripting::builtin::load!(lua, "RemoveBlip", "local remove = ...; local integer = math.tointeger; return function(blip) return remove(integer(blip) or 0) end")?
        .call::<Function>(remove.clone())?;
    globals.raw_set("RemoveBlip", named)?;
    let raw_remove = lua.create_function(move |_, pointer: Option<Table>| {
        let handle = pointer.map_or(Ok(0), |pointer| {
            pointer
                .raw_get::<Value>(2)
                .map(|value| value.as_integer().unwrap_or(0))
        })?;
        remove.call::<i32>(handle)?;
        Ok(false)
    })?;
    raw.push((0xd8c3_c1cd, raw_remove));
    Ok(())
}

fn token(handle: i32) -> u32 {
    (handle as u32).wrapping_sub(BLIP_HANDLE_BASE)
}

#[test]
fn queued_removals_free_capacity_without_reviving_stale_handles() -> mlua::Result<()> {
    let lua = Lua::new();
    let globals = lua.globals();
    let world = ScriptWorld::default();
    let (send, mut events) = mpsc::channel(1);
    register(
        &lua,
        &globals,
        &Some(world.clone()),
        42,
        Some(&send),
        &mut Vec::new(),
    )?;
    let add: Function = globals.get("AddBlipForCoord")?;
    let remove: Function = globals.get("RemoveBlip")?;
    let mut next = || {
        let Ok(ServerEvent::Blip(rpc)) = events.try_recv() else {
            panic!("missing blip event");
        };
        (rpc.token, matches!(rpc.operation, BlipOperation::Remove))
    };
    let position = (1.0, 2.0, 3.0);
    let original = add.call::<i32>(position)?;
    assert_eq!(next(), (token(original), false));
    let replacement = add.call::<i32>(position)?;
    assert_ne!(replacement, original);
    assert_eq!(remove.call::<i32>(original)?, original);
    assert_eq!(next(), (token(replacement), false));
    world.flush_blip_removals(&send);
    assert_eq!(next(), (token(original), true));
    world.flush_blip_removals(&send);
    assert_eq!(send.capacity(), 1);

    for _ in 1..8192 {
        assert_ne!(add.call::<i32>(position)?, 0);
        next();
    }
    assert_eq!(add.call::<i32>(position)?, 0);
    assert_eq!(remove.call::<i32>(replacement)?, replacement);
    assert_eq!(next(), (token(replacement), true));
    let reused = add.call::<i32>(position)?;
    assert_eq!(next(), (token(reused), false));
    assert!(reused > replacement);
    assert_eq!(add.call::<i32>(position)?, 0);
    assert_eq!(remove.call::<i32>(original)?, original);
    assert_eq!(next(), (token(original), true));
    assert_eq!(add.call::<i32>(position)?, 0);
    Ok(())
}
