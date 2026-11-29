use mlua::{Table, Value};

pub(super) fn scalar_slot(value: Value, hash: u32) -> mlua::Result<i32> {
    let value = match value {
        Value::Table(table) => table_data(table, hash)?,
        value => value,
    };
    match value {
        Value::Nil | Value::Boolean(false) => Ok(0),
        Value::Boolean(true) => Ok(1),
        Value::Integer(value) => Ok(value as i32),
        Value::Number(value) => Ok((value as f32).to_bits() as i32),
        // The stock Lua bridge replaces unexpected string pointers with a dummy scalar.
        Value::String(_) => Ok(0x7fed_cafe),
        other => Err(argument_error(
            hash,
            &format!("invalid lua type: {}", other.type_name()),
        )),
    }
}

fn table_data(table: Table, hash: u32) -> mlua::Result<Value> {
    fn is_scalar(value: &Value) -> bool {
        matches!(
            value,
            Value::Integer(_) | Value::Number(_) | Value::Boolean(_) | Value::String(_)
        )
    }

    let field = table.raw_get::<Value>("__data")?;
    if is_scalar(&field) {
        return Ok(field);
    }

    if let Some(metatable) = table.metatable() {
        let value = match metatable.raw_get::<Value>("__data")? {
            Value::Nil => return Err(argument_error(hash, "invalid table argument")),
            Value::Function(callback) => callback.call::<Value>(table)?,
            value => value,
        };
        if is_scalar(&value) {
            return Ok(value);
        }
        return Err(argument_error(hash, "invalid lua type in __data"));
    }

    Err(argument_error(hash, "invalid table argument"))
}

fn argument_error(hash: u32, message: &str) -> mlua::Error {
    mlua::Error::runtime(format!("native {hash:016x}: {message}"))
}
