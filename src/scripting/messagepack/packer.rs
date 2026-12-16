use mlua::{AnyUserData, MetaMethod, MultiValue, Result, UserData, UserDataMethods};

use super::*;

struct Packer(Options);

const METHODS: &str = "msgpack.packers";

impl UserData for Packer {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, _, key: Value| {
            lua.named_registry_value::<Table>(METHODS)?
                .raw_get::<Value>(key)
        });
        methods.add_meta_function(MetaMethod::Len, |_, data: AnyUserData| {
            Ok(data.user_value::<mlua::LuaString>()?.as_bytes().len())
        });
        methods.add_meta_function(MetaMethod::ToString, |_, data: AnyUserData| {
            data.user_value::<mlua::LuaString>()
        });
        methods.add_meta_function(MetaMethod::Close, |_, data: AnyUserData| data.destroy());
        for method in [
            MetaMethod::Call,
            MetaMethod::Add,
            MetaMethod::Shl,
            MetaMethod::Concat,
        ] {
            methods.add_meta_function(
                method,
                move |lua, (data, args): (AnyUserData, MultiValue)| {
                    let mode = if method == MetaMethod::Concat {
                        "append"
                    } else {
                        "encode"
                    };
                    append(lua, &data, mode, args)
                },
            );
        }
    }
}

pub(in crate::scripting) fn register(lua: &Lua, module: &Table) -> Result<()> {
    module.raw_set(
        "new",
        lua.create_function(|lua, ()| {
            let data = lua.create_userdata(Packer(Options::current(lua)))?;
            data.set_user_value(lua.create_string("")?)?;
            Ok(data)
        })?,
    )?;
    let packers = lua.create_table()?;
    let methods = lua.create_table()?;
    for name in [
        "nil",
        "null",
        "boolean",
        "string_compat",
        "_string",
        "string",
        "binary",
        "map",
        "array",
        "table",
        "_table",
        "unsigned",
        "signed",
        "integer",
        "float",
        "double",
        "number",
        "any",
        "true",
        "t",
        "false",
        "f",
        "fix_uint8",
        "fix_uint16",
        "fix_uint32",
        "fix_uint64",
        "fix_int8",
        "fix_int16",
        "fix_int32",
        "fix_int64",
        "uint8",
        "uint16",
        "uint32",
        "uint64",
        "int8",
        "int16",
        "int32",
        "int64",
        "char",
        "signed_char",
        "unsigned_char",
        "short",
        "long",
        "long_long",
        "unsigned_short",
        "unsigned_int",
        "unsigned_long",
        "unsigned_long_long",
        "signed_int16",
        "signed_int32",
        "signed_int64",
        "vector",
    ] {
        let function =
            lua.create_function(move |lua, (data, args): (AnyUserData, MultiValue)| {
                append(lua, &data, name, args)?;
                Ok(data)
            })?;
        packers.raw_set(name, &function)?;
        methods.raw_set(name, function)?;
    }
    lua.set_named_registry_value(METHODS, methods)?;
    module.raw_set("packers", packers)
}

#[cfg(test)]
thread_local! {
    static COPIED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn append(lua: &Lua, data: &AnyUserData, name: &str, args: MultiValue) -> Result<()> {
    let packer = data.borrow_mut::<Packer>()?;
    let options = packer.0;
    let mut writer = Writer {
        bytes: data.user_value::<mlua::LuaString>()?.as_bytes().to_vec(),
        resource: Some(options),
        state: false,
        lua: Some(lua),
    };
    #[cfg(test)]
    let prefix = writer.bytes.len();
    match name {
        "nil" | "null" => writer.value(Value::Nil, 0)?,
        "true" | "t" => writer.value(Value::Boolean(true), 0)?,
        "false" | "f" => writer.value(Value::Boolean(false), 0)?,
        "append" | "encode" => {
            for arg in args {
                if name == "encode" {
                    writer.value(arg, 0)?;
                } else if let Some(text) = lua.coerce_string(arg)? {
                    writer
                        .write_all(&text.as_bytes())
                        .map_err(|_| invalid_payload())?;
                }
            }
        }
        _ if args.is_empty() => return Err(Error::runtime("MessagePack pack needs input")),
        _ => {
            let array_length = args
                .back()
                .and_then(Value::as_table)
                .map_or(0, Table::raw_len);
            for arg in args {
                match name {
                    "any" => writer.value(arg, 1)?,
                    "boolean" => writer.value(
                        Value::Boolean(!matches!(arg, Value::Nil | Value::Boolean(false))),
                        1,
                    )?,
                    "string" | "string_compat" | "_string" | "binary" => {
                        let mode = match name {
                            "string_compat" => Strings::Compat,
                            "_string" => Strings::Standard,
                            "binary" => Strings::Binary,
                            _ => options.strings,
                        };
                        if let Some(text) = lua.coerce_string(arg)? {
                            writer.string(&text.as_bytes(), mode)?;
                        } else {
                            writer.string(&[], mode)?;
                        }
                    }
                    "vector" => {
                        if !matches!(&arg, Value::UserData(data) if data.is::<Vector>()) {
                            return Err(Error::runtime("invalid vector type"));
                        }
                        writer.value(arg, 1)?;
                    }
                    "array" | "map" | "table" | "_table" => {
                        let Value::Table(table) = arg else {
                            return Err(Error::runtime("table expected"));
                        };
                        match name {
                            "array" => writer.array(table, 2, array_length)?,
                            "map" => {
                                let mut count = 0;
                                table.for_each::<Value, Value>(|_, _| {
                                    count += 1;
                                    Ok(())
                                })?;
                                writer.map(table, 2, count)?;
                            }
                            "table" => writer.value(Value::Table(table), 1)?,
                            _ => writer.table(table, 2)?,
                        }
                    }
                    "float" | "double" => {
                        let number = lua.coerce_number(arg)?.unwrap_or(0.0);
                        if name == "float" {
                            encode::write_f32(&mut writer, number as f32)
                        } else {
                            encode::write_f64(&mut writer, number)
                        }
                        .map_err(|_| invalid_payload())?;
                    }
                    "number" if arg.is_integer() => writer.value(arg, 1)?,
                    "number" if options.numbers == Numbers::Integer => {
                        writer.integer(lua.coerce_integer(arg)?.unwrap_or(0), !options.unsigned)?;
                    }
                    "number" => {
                        writer.value(Value::Number(lua.coerce_number(arg)?.unwrap_or(0.0)), 1)?
                    }
                    _ => pack_integer(&mut writer, name, lua.coerce_integer(arg)?.unwrap_or(0))?,
                }
            }
        }
    }
    #[cfg(test)]
    COPIED_BYTES.set(COPIED_BYTES.get() + prefix + writer.bytes.len());
    data.set_user_value(lua.create_string(writer.bytes)?)
}

fn pack_integer(writer: &mut Writer, name: &str, value: i64) -> Result<()> {
    match name {
        "fix_uint8" => encode::write_u8(writer, value as u8),
        "fix_uint16" => encode::write_u16(writer, value as u16),
        "fix_uint32" => encode::write_u32(writer, value as u32),
        "fix_uint64" => encode::write_u64(writer, value as u64),
        "fix_int8" => encode::write_i8(writer, value as i8),
        "fix_int16" => encode::write_i16(writer, value as i16),
        "fix_int32" => encode::write_i32(writer, value as i32),
        "fix_int64" => encode::write_i64(writer, value),
        "uint8" | "unsigned_char" => encode::write_uint(writer, value as u8 as u64).map(|_| ()),
        "uint16" | "unsigned_short" => encode::write_uint(writer, value as u16 as u64).map(|_| ()),
        "uint32" | "unsigned_int" | "unsigned_long" => {
            encode::write_uint(writer, value as u32 as u64).map(|_| ())
        }
        "uint64" | "unsigned" | "unsigned_long_long" => {
            encode::write_uint(writer, value as u64).map(|_| ())
        }
        "int8" | "char" | "signed_char" => return writer.integer(value as i8 as i64, false),
        "int16" | "short" | "signed_int16" => {
            return writer.integer(value as i16 as i64, name == "signed_int16");
        }
        "int32" | "integer" | "long" | "signed_int32" => {
            return writer.integer(value as i32 as i64, name == "signed_int32");
        }
        "int64" | "signed" | "long_long" | "signed_int64" => {
            return writer.integer(value, name == "signed_int64");
        }
        _ => return Err(Error::runtime("unknown integer encoding")),
    }
    .map_err(|_| invalid_payload())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packer_vm() -> Result<Lua> {
        let lua = Lua::new();
        let module = lua.create_table()?;
        register(&lua, &module)?;
        lua.globals().set("msgpack", module)?;
        Ok(lua)
    }

    #[test]
    fn snapshots_and_failed_appends() -> Result<()> {
        let lua = packer_vm()?;
        lua.globals().set("limit", MAX_BYTES)?;
        lua.load(
            r#"
            local p = msgpack.new()
            p(1)
            local snapshot = tostring(p)
            local fill = string.rep("\0", limit - 2)
            local _ = p .. fill
            assert(#p == limit - 1)
            assert(not pcall(function() p(2, 3) end))
            assert(tostring(p) == snapshot .. fill)
            p(4)
            assert(#p == limit and snapshot == "\1")
            assert(not pcall(function() p(5) end))
            assert(tostring(p) == "\1" .. fill .. "\4")
        "#,
        )
        .exec()
    }

    #[test]
    #[ignore = "release measurement"]
    fn sequential_appends() -> Result<()> {
        let lua = packer_vm()?;
        let run = lua
            .load(
                r#"
            local n = ...
            local p = msgpack.new()
            for i = 1, n do p(1) end
            assert(#p == n)
            return tostring(p)
        "#,
            )
            .into_function()?;
        for n in [1000, 10000] {
            let expected = vec![1u8; n];
            for _ in 0..5 {
                lua.gc_collect()?;
                COPIED_BYTES.set(0);
                let start = std::time::Instant::now();
                for _ in 0..10 {
                    let result = run.call::<mlua::LuaString>(n)?;
                    assert_eq!(&*result.as_bytes(), expected);
                }
                eprintln!(
                    "{n} {:?} lua={} copied={}",
                    start.elapsed() / 10,
                    lua.used_memory(),
                    COPIED_BYTES.get() / 10
                );
            }
        }
        Ok(())
    }
}
