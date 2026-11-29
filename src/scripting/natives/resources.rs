use std::rc::Rc;

use mlua::{Lua, LuaString, Table, Value};

use crate::scripting::ScriptResources;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<()> {
    let resource = resource.to_owned();
    globals.raw_set(
        "GetCurrentResourceName",
        lua.create_function(move |lua, ()| lua.create_string(&resource))?,
    )?;
    let states = Rc::clone(&resources);
    globals.raw_set(
        "GetResourceState",
        lua.create_function(move |_, name: LuaString| {
            let state = name
                .to_str()
                .ok()
                .and_then(|name| states.states.get(name.as_ref()))
                .map_or("missing", |state| state.get().as_str());
            Ok(state)
        })?,
    )?;

    let enumeration = Rc::clone(&resources);
    globals.raw_set(
        "GetNumResources",
        lua.create_function(move |_, ()| Ok(enumeration.snapshot_count()))?,
    )?;
    globals.raw_set(
        "GetResourceByFindIndex",
        lua.create_function(move |lua, index: Value| {
            let index = find_index(index)?;
            index
                .and_then(|index| resources.snapshot_name(index))
                .map(|name| lua.create_string(name))
                .transpose()
        })?,
    )?;
    Ok(())
}

fn find_index(value: Value) -> mlua::Result<Option<usize>> {
    let value = match value {
        Value::Table(table) => index_from_table(table)?,
        value => value,
    };
    let index = match value {
        Value::Nil | Value::Boolean(false) => 0,
        Value::Boolean(true) => 1,
        // The FXServer Lua bridge packs integers and floats into native argument slots.
        Value::Integer(value) => value as i32,
        Value::Number(value) => (value as f32).to_bits() as i32,
        Value::String(_) => return Ok(None),
        other => {
            return Err(index_error(&format!(
                "invalid lua type: {}",
                other.type_name()
            )));
        }
    };
    Ok(usize::try_from(index).ok())
}

fn index_from_table(table: Table) -> mlua::Result<Value> {
    fn index_data(value: &Value) -> bool {
        matches!(
            value,
            Value::Integer(_) | Value::Number(_) | Value::Boolean(_) | Value::String(_)
        )
    }

    let field = table.raw_get::<Value>("__data")?;
    if index_data(&field) {
        return Ok(field);
    }

    if let Some(metatable) = table.metatable() {
        let value = match metatable.raw_get::<Value>("__data")? {
            Value::Nil => return Err(index_error("invalid table argument")),
            Value::Function(callback) => callback.call::<Value>(table)?,
            value => value,
        };
        if index_data(&value) {
            return Ok(value);
        }
        return Err(index_error("invalid lua type in __data"));
    }

    Err(index_error("invalid table argument"))
}

fn index_error(message: &str) -> mlua::Error {
    mlua::Error::runtime(format!("native 00000000387246b7: {message}"))
}
