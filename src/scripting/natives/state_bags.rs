use mlua::{Error, Function, Lua, LuaString, Table, Value};

use super::arguments::{c_string, scalar_argument};
use crate::{scripting::messagepack, server::ScriptWorld};

const SET: u32 = 0x8d50_e33a;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
    let read = world.clone();
    let get_value = lua.create_function(move |lua, (name, key): (LuaString, LuaString)| {
        let Some(value) = read.as_ref().and_then(|world| {
            world.state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
        }) else {
            return Ok(Value::Nil);
        };
        messagepack::unpack_state(lua, &value)
    })?;
    globals.raw_set("GetStateBagValue", &get_value)?;

    let read = world.clone();
    globals.raw_set(
        "GetStateBagKeys",
        lua.create_function(move |lua, name: LuaString| {
            let keys = read.as_ref().map_or_else(Vec::new, |world| {
                world.state_bag_keys(c_string(&name.as_bytes()))
            });
            let keys = keys
                .iter()
                .map(|key| lua.create_string(key))
                .collect::<mlua::Result<Vec<_>>>()?;
            lua.create_sequence_from(keys)
        })?,
    )?;

    let read = world.clone();
    globals.raw_set(
        "StateBagHasKey",
        lua.create_function(move |_, (name, key): (LuaString, LuaString)| {
            Ok(read
                .as_ref()
                .and_then(|world| {
                    world.state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
                })
                .is_some_and(|data| data != [0xc0]))
        })?,
    )?;

    let slot = scalar_argument(lua, SET)?;
    let write = world.clone();
    globals.raw_set(
        "SetStateBagValue",
        lua.create_function(
            move |lua,
                  (name, key, data, length, replicate): (
                LuaString,
                LuaString,
                LuaString,
                Value,
                Value,
            )| {
                let length = slot.call::<i32>(length)? as u32 as usize;
                let data = data.as_bytes();
                let data = data
                    .get(..length)
                    .ok_or_else(|| Error::runtime("state bag payload length exceeds its input"))?;
                messagepack::unpack_state(lua, data)?;
                if let Some(world) = &write {
                    world.set_state_bag(
                        c_string(&name.as_bytes()),
                        c_string(&key.as_bytes()),
                        data,
                        slot.call::<i32>(replicate)? != 0,
                    );
                }
                Ok(())
            },
        )?,
    )?;

    let write = world.clone();
    let set_value = lua.create_function(
        move |_, (name, key, value, replicate): (LuaString, LuaString, Value, Option<bool>)| {
            if let Some(world) = &write {
                let value = messagepack::pack_state(value)?;
                world.set_state_bag(
                    c_string(&name.as_bytes()),
                    c_string(&key.as_bytes()),
                    &value,
                    replicate.unwrap_or(false),
                );
            }
            Ok(())
        },
    )?;
    let read = world.clone();
    let slot = scalar_argument(lua, 0x3bb7_8f05)?;
    let ensure = lua.create_function(move |_, handle: Value| {
        let handle = slot.call::<i32>(handle)?;
        if let Some(world) = &read
            && handle != 0
            && world.entity_for_handle(handle).is_none()
        {
            return Err(Error::runtime(format!(
                "Tried to access invalid entity: {handle}"
            )));
        }
        Ok(())
    })?;
    globals.raw_set("EnsureEntityStateBag", &ensure)?;

    let (entity, player, global): (Function, Function, Table) = lua
        .load(include_str!("state_bags.lua"))
        .set_name("State bag helpers")
        .call((
            ensure,
            globals.raw_get::<Function>("NetworkGetNetworkIdFromEntity")?,
            get_value,
            set_value,
        ))?;
    globals.raw_set("Entity", entity)?;
    globals.raw_set("Player", player)?;
    globals.raw_set("GlobalState", global)?;
    Ok(())
}
