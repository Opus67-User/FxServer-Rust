use std::rc::Rc;

use mlua::{Error, Function, Lua, LuaString, Result, Table, Value};

use super::{arguments::c_string, kvp::KvpStore};
use crate::{
    hash::rage_hash,
    scripting::ScriptResources,
    server::{ScriptWorld, SpawnKind},
};

pub(super) const RESULT: &str = "any";

const CREATE_AUTOMOBILE: i64 = 0x0722_a2ca;
const RELEASE_ENTITY: i64 = 0xadf2_267c;
const SET_LOCKDOWN: i64 = 0x0071_321b;
const GET_KVP: i64 = 0x867e_9676;
const GET_KVP_PROPERTY: i64 = 0xb4ce_2238;
const GET_RAW_KVP: i64 = 0xff36_4207;
const SET_RAW_KVP: i64 = 0xf1c4_2cf8;
const SET_RAW_KVP_NO_SYNC: i64 = 0x0b1c_a958;

pub(super) const BINDINGS: [(i64, &str, &str); 8] = [
    (CREATE_AUTOMOBILE, "CREATE_AUTOMOBILE", "iffff"),
    (RELEASE_ENTITY, "SET_ENTITY_AS_NO_LONGER_NEEDED", "P"),
    (SET_LOCKDOWN, "SET_SYNC_ENTITY_LOCKDOWN_MODE", "s"),
    (GET_KVP, "GET_RESOURCE_KVP", "s"),
    (GET_KVP_PROPERTY, "GET_RESOURCE_KVP_PROPERTY", "s"),
    (GET_RAW_KVP, "GET_RESOURCE_RAW_KVP", "sp"),
    (SET_RAW_KVP, "SET_RESOURCE_RAW_KVP", "ssi"),
    (SET_RAW_KVP_NO_SYNC, "SET_RESOURCE_RAW_KVP_NO_SYNC", "ssi"),
];

fn required(value: Option<LuaString>, hash: i64, index: usize) -> Result<LuaString> {
    super::arguments::required_string(value, hash, index)
}

pub(super) fn register(
    lua: &Lua,
    resource: &str,
    resources: &ScriptResources,
    store: Rc<KvpStore>,
) -> Result<Vec<(i64, Function)>> {
    let mut natives = entities(lua, resource, resources.world.as_ref())?;
    natives.extend(kvp(lua, Rc::from(resource), store)?);
    Ok(natives)
}

fn entities(
    lua: &Lua,
    resource: &str,
    world: Option<&ScriptWorld>,
) -> Result<Vec<(i64, Function)>> {
    let owner = rage_hash(resource.bytes().map(|byte| byte.to_ascii_lowercase()));
    let write = world.cloned();
    let automobile = lua.create_function(
        move |_, (model, x, y, z, heading): (u32, f32, f32, f32, f32)| {
            let transform = [x, y, z, heading];
            Ok(write
                .as_ref()
                .and_then(|world| world.spawn(model, SpawnKind::Automobile, transform, owner))
                .unwrap_or(0))
        },
    )?;
    let write = world.cloned();
    let release = lua.create_function(move |_, output: Option<Table>| {
        let Some(output) = output else {
            let message = super::arguments::null_argument_message(RELEASE_ENTITY, 0);
            return Err(Error::runtime(message));
        };
        let handle = match output.raw_get(2)? {
            Value::Integer(handle) => handle as i32,
            Value::Number(bits) => (bits as f32).to_bits() as i32,
            _ => 0,
        };
        if handle == 0 {
            return Ok(());
        }
        let known = write
            .as_ref()
            .is_some_and(|world| world.disown_entity(handle));
        if !known {
            return Err(Error::runtime(format!(
                "native {RELEASE_ENTITY:016x}: Tried to access invalid entity: {handle}"
            )));
        }
        output.raw_set(2, 0)
    })?;
    let write = world.cloned();
    let lockdown = lua.create_function(move |_, mode: Option<LuaString>| {
        let mode = required(mode, SET_LOCKDOWN, 0)?;
        if let Some(world) = &write {
            world.set_default_lockdown(c_string(&mode.as_bytes()));
        }
        Ok(())
    })?;
    Ok(vec![
        (CREATE_AUTOMOBILE, automobile),
        (RELEASE_ENTITY, release),
        (SET_LOCKDOWN, lockdown),
    ])
}

fn kvp(lua: &Lua, resource: Rc<str>, store: Rc<KvpStore>) -> Result<Vec<(i64, Function)>> {
    let (owner, read) = (Rc::clone(&resource), Rc::clone(&store));
    let get = lua.create_function(move |lua, key: Option<LuaString>| {
        let key = required(key, GET_KVP, 0)?;
        let value = read.get(&owner, &key.as_bytes(), |value| {
            super::kvp::decode_any(lua, value)
        })?;
        Ok(value.unwrap_or(Value::Nil))
    })?;
    let read = Rc::clone(&store);
    let property = lua.create_function(move |_, name: Option<LuaString>| {
        let name = required(name, GET_KVP_PROPERTY, 0)?;
        read.property(c_string(&name.as_bytes()))
            .map_err(Error::external)
    })?;
    let (owner, read) = (Rc::clone(&resource), Rc::clone(&store));
    let get_raw = lua.create_function(move |lua, key: Option<LuaString>| {
        let key = required(key, GET_RAW_KVP, 0)?;
        let value = read.get(&owner, &key.as_bytes(), |value| {
            Ok((lua.create_string(c_string(value))?, value.len() as i32))
        })?;
        Ok(value.unzip())
    })?;
    let set_raw = |hash: i64, sync: bool| {
        let (owner, write) = (Rc::clone(&resource), Rc::clone(&store));
        lua.create_function(
            move |_, (key, value, size): (Option<LuaString>, Option<LuaString>, u32)| {
                let key = required(key, hash, 0)?;
                let value = required(value, hash, 1)?;
                let value = value.as_bytes();
                let size = value.len().min(size as usize);
                write
                    .put(&owner, &key.as_bytes(), &value[..size], sync)
                    .map_err(Error::external)
            },
        )
    };
    Ok(vec![
        (GET_KVP, get),
        (GET_KVP_PROPERTY, property),
        (GET_RAW_KVP, get_raw),
        (SET_RAW_KVP, set_raw(SET_RAW_KVP, true)?),
        (SET_RAW_KVP_NO_SYNC, set_raw(SET_RAW_KVP_NO_SYNC, false)?),
    ])
}

#[cfg(test)]
#[test]
fn hashes_belong_to_their_names() {
    for (hash, name, _) in BINDINGS {
        let name = name.bytes().map(|byte| byte.to_ascii_lowercase());
        assert_eq!(hash, i64::from(rage_hash(name)));
    }
}
