use mlua::{Error, Lua, MultiValue, Result, Table, Value};

use crate::scripting::{library, messagepack};

pub(super) fn register(lua: &Lua, module: &Table) -> Result<()> {
    for (name, next) in [("unpack", false), ("next", true)] {
        module.raw_set(
            name,
            lua.create_function(move |lua, mut arguments: MultiValue| {
                let input = arguments.pop_front();
                let start = arguments.pop_front().unwrap_or(Value::Nil);
                let limit = arguments.pop_front().unwrap_or(Value::Nil);
                let end = arguments.pop_front().unwrap_or(Value::Nil);
                unpack(lua, input, start, limit, end, next).map_err(|error| {
                    let Error::RuntimeError(message) = error else {
                        return error;
                    };
                    let shown = library::qualified_name(lua, name).unwrap_or_else(|| name.into());
                    let message = message.replace("'msgpack.unpack'", &format!("'{shown}'"));
                    library::located(lua, Error::RuntimeError(message))
                })
            })?,
        )?;
    }
    Ok(())
}

fn argument_error(index: usize, message: impl std::fmt::Display) -> Error {
    Error::runtime(format!(
        "bad argument #{index} to 'msgpack.unpack' ({message})"
    ))
}

fn position(value: Value, index: usize, default: usize) -> Result<usize> {
    match value {
        Value::Nil => Ok(default),
        Value::Integer(value) => {
            usize::try_from(value).map_err(|_| argument_error(index, "invalid integer argument"))
        }
        _ => Err(argument_error(index, "integer expected")),
    }
}

fn unpack(
    lua: &Lua,
    input: Option<Value>,
    start: Value,
    limit: Value,
    end: Value,
    next: bool,
) -> Result<MultiValue> {
    let input = input.ok_or_else(|| argument_error(1, "string expected, got no value"))?;
    let kind = input.type_name();
    let input = lua
        .coerce_string(input)?
        .ok_or_else(|| argument_error(1, format!("string expected, got {kind}")))?;
    let start = position(start, 2, 1)?;
    let limit = match limit {
        Value::Nil => i32::from(next),
        value => {
            let kind = value.type_name();
            let is_number = lua.coerce_number(value.clone())?.is_some();
            lua.coerce_integer(value)?.ok_or_else(|| {
                if is_number {
                    argument_error(3, "number has no integer representation")
                } else {
                    argument_error(3, format!("number expected, got {kind}"))
                }
            })? as i32
        }
    };
    let end = position(end, 4, 0)?;
    if start == 0 {
        return Ok(MultiValue::from_vec(vec![Value::Integer(0), Value::Nil]));
    }
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Ok(MultiValue::new());
    }
    let limit = usize::try_from(limit).map_err(|_| Error::runtime("invalid limit"))?;
    let offset = start - 1;
    if offset > bytes.len() {
        return Err(Error::runtime("start offset greater than input length"));
    }
    if end != 0 && end < offset {
        return Err(Error::runtime("end position less than offset"));
    }
    if end > bytes.len() {
        return Err(Error::runtime(
            "ending offset greater than input ending position",
        ));
    }
    let end = if end == 0 { bytes.len() } else { end };
    if end - offset > messagepack::MAX_BYTES {
        return Err(Error::runtime(
            "MessagePack unpack input exceeds the byte limit",
        ));
    }
    messagepack::unpack_resource(lua, &bytes[offset..end], limit, next.then_some(start))
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use mlua::Function;

    use super::*;

    #[test]
    fn matches_stock_unpack_errors() -> Result<()> {
        let lua = crate::scripting::test_vm().map_err(Error::external)?;
        crate::scripting::stock_functions::install(&lua)?;
        let records = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&records);
        lua.globals().raw_set(
            "print",
            lua.create_function(move |_, record: String| {
                if record.starts_with("[msgpack-unpack-error]") {
                    captured.borrow_mut().push(record);
                }
                Ok(())
            })?,
        )?;
        lua.load(include_str!(
            "../../../tests/fixtures/msgpack_unpack_probe/probe.lua"
        ))
        .exec()?;
        let expected =
            include_str!("../../../tests/fixtures/msgpack_unpack_probe/stock-errors.records")
                .lines()
                .collect::<Vec<_>>();
        assert_eq!(*records.borrow(), expected);
        Ok(())
    }

    #[test]
    fn bounds_resource_unpack_work() -> Result<()> {
        let lua = Lua::new();
        let module = lua.create_table()?;
        register(&lua, &module)?;
        let unpack: Function = module.raw_get("unpack")?;
        for input in [
            vec![0; messagepack::MAX_BYTES + 1],
            vec![0; 4097],
            [vec![0x91; 33], vec![0xc0]].concat(),
            vec![0xdd, 0xff, 0xff, 0xff, 0xff],
        ] {
            assert!(
                unpack
                    .call::<MultiValue>(lua.create_string(&input)?)
                    .is_err()
            );
        }
        Ok(())
    }
}
