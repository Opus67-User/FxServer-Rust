mod changes;

use std::rc::Rc;

use mlua::{Error, Function, Lua, LuaString, Table, Value};

use super::arguments::{c_string, scalar_argument, string_argument};
use crate::scripting::{administration::invalid_argument, messagepack};

pub(in crate::scripting) use changes::StateBags;

const SET: u32 = 0x8d50_e33a;
pub(super) const ADD_HANDLER: i64 = 0x5ba3_5aaf;
const REMOVE_HANDLER: u32 = 0xd36b_e661;
const ENTITY_FROM_BAG: u32 = 0x4bdf_1867;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    bags: &Rc<StateBags>,
    get_reference: &Function,
) -> mlua::Result<Function> {
    let read = bags.world.clone();
    let get_value = lua.create_function(move |lua, (name, key): (LuaString, LuaString)| {
        let Some(value) =
            read.state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
        else {
            return Ok(Value::Nil);
        };
        messagepack::unpack_state(lua, &value)
    })?;
    globals.raw_set("GetStateBagValue", &get_value)?;

    let read = bags.world.clone();
    globals.raw_set(
        "GetStateBagKeys",
        lua.create_function(move |lua, name: LuaString| {
            let keys = read.state_bag_keys(c_string(&name.as_bytes()));
            let keys = keys
                .iter()
                .map(|key| lua.create_string(key))
                .collect::<mlua::Result<Vec<_>>>()?;
            lua.create_sequence_from(keys)
        })?,
    )?;

    let read = bags.world.clone();
    globals.raw_set(
        "StateBagHasKey",
        lua.create_function(move |_, (name, key): (LuaString, LuaString)| {
            Ok(read
                .state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
                .is_some_and(|data| data != [0xc0]))
        })?,
    )?;

    let slot = scalar_argument(lua, SET)?;
    let write = Rc::clone(bags);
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
                write.write(
                    c_string(&name.as_bytes()),
                    c_string(&key.as_bytes()),
                    data,
                    slot.call::<i32>(replicate)? != 0,
                )?;
                Ok(())
            },
        )?,
    )?;

    let write = Rc::clone(bags);
    let set_value = lua.create_function(
        move |_, (name, key, value, replicate): (LuaString, LuaString, Value, Option<bool>)| {
            let value = messagepack::pack_state(value)?;
            write.write(
                c_string(&name.as_bytes()),
                c_string(&key.as_bytes()),
                &value,
                replicate.unwrap_or(false),
            )?;
            Ok(())
        },
    )?;
    let read = bags.world.clone();
    let slot = scalar_argument(lua, 0x3bb7_8f05)?;
    let ensure = lua.create_function(move |_, handle: Value| {
        let handle = slot.call::<i32>(handle)?;
        if handle != 0 && read.entity_for_handle(handle).is_none() {
            return Err(Error::runtime(format!(
                "Tried to access invalid entity: {handle}"
            )));
        }
        Ok(())
    })?;
    globals.raw_set("EnsureEntityStateBag", &ensure)?;

    let read = bags.world.clone();
    let string = string_argument(lua)?;
    globals.raw_set(
        "GetEntityFromStateBagName",
        lua.create_function(move |_, name: Value| {
            let name = string
                .call::<Option<LuaString>>(name)?
                .ok_or_else(|| invalid_argument(ENTITY_FROM_BAG, 0))?;
            Ok(read
                .entity_from_state_bag_name(c_string(&name.as_bytes()))
                .map_or(0, |entity| entity.handle))
        })?,
    )?;

    let write = Rc::clone(bags);
    let slot = scalar_argument(lua, REMOVE_HANDLER)?;
    globals.raw_set(
        "RemoveStateBagChangeHandler",
        lua.create_function(move |_, cookie: Value| {
            write.remove(slot.call(cookie)?);
            Ok(false)
        })?,
    )?;

    let owner: Rc<str> = Rc::from(resource);
    let write = Rc::clone(bags);
    let string = string_argument(lua)?;
    let add = lua.create_function(move |_, (key, bag, reference): (Value, Value, Value)| {
        let filter = |value| {
            string
                .call::<Option<LuaString>>(value)
                .map(|name| name.map_or_else(Vec::new, |name| c_string(&name.as_bytes()).to_vec()))
        };
        let key = filter(key)?;
        let bag = filter(bag)?;
        let reference = string
            .call::<Option<LuaString>>(reference)?
            .ok_or_else(|| invalid_argument(ADD_HANDLER as u32, 2))?;
        write.add(Rc::clone(&owner), bag, key, c_string(&reference.as_bytes()))
    })?;
    let named = lua
        .load(
            "local add, ref = ...; return function(key, bag, fn) return add(key, bag, ref(fn)) end",
        )
        .set_name("State bag change handler registration")
        .call::<Function>((&add, get_reference))?;
    globals.raw_set("AddStateBagChangeHandler", named)?;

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
    Ok(add)
}
