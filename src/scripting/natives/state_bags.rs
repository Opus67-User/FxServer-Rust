mod changes;

use std::rc::Rc;

use mlua::{Error, Function, Lua, LuaString, Table, Value};

use super::arguments::{
    ScalarArgument, c_string, convert_string, scalar_argument, string_argument,
};
use crate::scripting::messagepack;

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
    let string = string_argument(lua)?;
    let read = bags.world.clone();
    let convert = string.clone();
    let get_value = lua.create_function(move |lua, (name, key): (Value, Value)| {
        let name = convert_string(&convert, name, 0x637f_4c75, 0)?;
        let key = convert_string(&convert, key, 0x637f_4c75, 1)?;
        let Some(value) =
            read.state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
        else {
            return Ok(Value::Nil);
        };
        messagepack::unpack_state(lua, &value)
    })?;
    globals.raw_set("GetStateBagValue", &get_value)?;

    let read = bags.world.clone();
    let convert = string.clone();
    globals.raw_set(
        "GetStateBagKeys",
        lua.create_function(move |lua, name: Value| {
            let name = convert_string(&convert, name, 0x78d8_64c7, 0)?;
            let keys = read.state_bag_keys(c_string(&name.as_bytes()));
            let keys = keys
                .iter()
                .map(|key| lua.create_string(key))
                .collect::<mlua::Result<Vec<_>>>()?;
            lua.create_sequence_from(keys)
        })?,
    )?;

    let read = bags.world.clone();
    let convert = string.clone();
    globals.raw_set(
        "StateBagHasKey",
        lua.create_function(move |_, (name, key): (Value, Value)| {
            let name = convert_string(&convert, name, 0x0012_a330, 0)?;
            let key = convert_string(&convert, key, 0x0012_a330, 1)?;
            Ok(read
                .state_bag_value(c_string(&name.as_bytes()), c_string(&key.as_bytes()))
                .is_some_and(|data| data != [0xc0]))
        })?,
    )?;

    let slot = scalar_argument(lua, SET)?;
    let convert = string.clone();
    let write = Rc::clone(bags);
    globals.raw_set(
        "SetStateBagValue",
        lua.create_function(
            move |lua,
                  (name, key, data, length, replicate): (
                Value,
                Value,
                Value,
                Value,
                Value,
            )| {
                let name = convert_string(&convert, name, SET, 0)?;
                let key = convert_string(&convert, key, SET, 1)?;
                let data = convert_string(&convert, data, SET, 2)?;
                let length = slot.call::<i32>(length)? as u32 as usize;
                let data = data.as_bytes();
                let data = data
                    .get(..length)
                    .ok_or_else(|| {
                    Error::runtime(format!(
                        "native {SET:016x}: arg[2]: buffer length too large ({length} > {})",
                        data.len()
                    ))
                })?;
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
    let slot = ScalarArgument::new(lua, 0x3bb7_8f05)?;
    let ensure = lua.create_function(move |_, handle: Value| {
        let handle = slot.word(handle)?;
        if handle != 0 && read.script_entity(handle).is_none() {
            return Err(slot.invalid_entity(handle));
        }
        Ok(())
    })?;
    globals.raw_set("EnsureEntityStateBag", &ensure)?;

    let read = bags.world.clone();
    let string = string_argument(lua)?;
    globals.raw_set(
        "GetEntityFromStateBagName",
        lua.create_function(move |_, name: Value| {
            let name = convert_string(&string, name, ENTITY_FROM_BAG, 0)?;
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
        let reference = convert_string(&string, reference, ADD_HANDLER as u32, 2)?;
        write.add(Rc::clone(&owner), bag, key, c_string(&reference.as_bytes()))
    })?;
    let named = lua
        .load(
            "local add, ref = ...; return function(key, bag, fn) return add(key, bag, ref(fn)) end",
        )
        .set_name("State bag change handler registration")
        .call::<Function>((&add, get_reference))?;
    globals.raw_set("AddStateBagChangeHandler", named)?;

    let (entity, player, global): (Function, Function, Table) =
        crate::scripting::builtin::STATE_BAGS.load(lua)?.call((
            ensure,
            globals.raw_get::<Function>("NetworkGetNetworkIdFromEntity")?,
            globals.raw_get::<Function>("NetworkGetEntityFromNetworkId")?,
            get_value,
            set_value,
            globals
                .raw_get::<Table>("msgpack")?
                .raw_get::<Function>("extend")?,
        ))?;
    globals.raw_set("Entity", entity)?;
    globals.raw_set("Player", player)?;
    globals.raw_set("GlobalState", global)?;
    Ok(add)
}
