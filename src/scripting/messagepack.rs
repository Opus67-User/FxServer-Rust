use std::io::{self, Write};

use mlua::{Error, Lua, MultiValue, Table, Value};
use rmp::{Marker, encode};

use super::natives::{references, vectors::Vector};

pub(super) const MAX_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 32;
const RESOURCE_TABLE_DEPTH: usize = 16;
const FUNCTION_REF: i8 = 10;
const LOCAL_FUNCTION_REF: i8 = 11;

#[derive(Default)]
struct Writer<'a> {
    bytes: Vec<u8>,
    lua: Option<&'a Lua>,
    resource_pack: bool,
}

impl Write for Writer<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.bytes.len() + data.len() > MAX_BYTES {
            return Err(io::Error::other("script payload too large"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn invalid_payload() -> Error {
    Error::runtime("invalid or oversized script payload")
}

impl Writer<'_> {
    fn value(&mut self, value: Value, depth: usize) -> mlua::Result<()> {
        if depth > MAX_DEPTH {
            return Err(invalid_payload());
        }
        if self.resource_pack && depth >= RESOURCE_TABLE_DEPTH && matches!(value, Value::Table(_)) {
            return encode::write_nil(self).map_err(|_| invalid_payload());
        }
        if let Some(lua) = self.lua
            && let Some(reference) = references::encode_callable(lua, &value)?
        {
            return self.extension(FUNCTION_REF, reference.as_bytes());
        }
        match value {
            Value::Nil => encode::write_nil(self).map_err(|_| invalid_payload()),
            Value::Boolean(value) => encode::write_bool(self, value).map_err(|_| invalid_payload()),
            Value::Integer(value) => {
                encode::write_sint(self, value).map_err(|_| invalid_payload())?;
                Ok(())
            }
            Value::Number(value) => encode::write_f64(self, value).map_err(|_| invalid_payload()),
            Value::String(value) => {
                let bytes = value.as_bytes();
                if bytes.len() > MAX_BYTES {
                    return Err(invalid_payload());
                }
                if self.resource_pack && (32..=u16::MAX as usize).contains(&bytes.len()) {
                    self.write_all(&[Marker::Str16.to_u8()])
                        .and_then(|()| self.write_all(&(bytes.len() as u16).to_be_bytes()))
                        .map_err(|_| invalid_payload())?;
                } else {
                    encode::write_str_len(self, bytes.len() as u32)
                        .map_err(|_| invalid_payload())?;
                }
                self.write_all(&bytes).map_err(|_| invalid_payload())
            }
            Value::Table(value) => self.table(value, depth + 1),
            Value::UserData(data) if data.is::<Vector>() => {
                let vector = *data.borrow::<Vector>()?;
                self.extension(vector.tag(), &vector.bytes())
            }
            other if self.resource_pack => Err(Error::runtime(format!(
                "type <{}> cannot be msgpack'd",
                other.type_name()
            ))),
            other => Err(Error::runtime(format!(
                "unsupported script transfer value type: {}",
                other.type_name()
            ))),
        }
    }

    fn extension(&mut self, tag: i8, bytes: &[u8]) -> mlua::Result<()> {
        encode::write_ext_meta(self, bytes.len() as u32, tag).map_err(|_| invalid_payload())?;
        self.write_all(bytes).map_err(|_| invalid_payload())
    }

    fn table(&mut self, table: Table, depth: usize) -> mlua::Result<()> {
        let boundary = table.raw_len();
        let mut count = 0;
        let mut is_array = true;
        for pair in table.pairs::<Value, Value>() {
            let (key, _) = pair?;
            count += 1;
            is_array &=
                matches!(key, Value::Integer(index) if index > 0 && index as usize <= boundary);
        }
        if count == boundary && is_array {
            encode::write_array_len(self, count as u32).map_err(|_| invalid_payload())?;
            for index in 1..=count {
                self.value(table.raw_get(index)?, depth)?;
            }
        } else {
            encode::write_map_len(self, count as u32).map_err(|_| invalid_payload())?;
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                self.value(key, depth)?;
                self.value(value, depth)?;
            }
        }
        Ok(())
    }
}

pub(super) fn pack(args: MultiValue) -> mlua::Result<Vec<u8>> {
    pack_in(Writer::default(), args)
}

pub(super) fn pack_for(lua: &Lua, args: MultiValue) -> mlua::Result<Vec<u8>> {
    pack_in(
        Writer {
            lua: Some(lua),
            ..Writer::default()
        },
        args,
    )
}

fn pack_in(mut writer: Writer<'_>, args: MultiValue) -> mlua::Result<Vec<u8>> {
    encode::write_array_len(&mut writer, args.len() as u32).map_err(|_| invalid_payload())?;
    for arg in args {
        writer.value(arg, 0)?;
    }
    Ok(writer.bytes)
}

pub(super) fn pack_resource(lua: &Lua, args: MultiValue) -> mlua::Result<Vec<u8>> {
    if args.is_empty() {
        return Err(Error::runtime(
            "bad argument #0 to 'pack' (MessagePack pack needs input)",
        ));
    }
    let mut writer = Writer {
        lua: Some(lua),
        resource_pack: true,
        ..Writer::default()
    };
    for arg in args {
        writer.value(arg, 0)?;
    }
    Ok(writer.bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadMode {
    Transfer,
    State,
    Resource,
}

struct Reader<'a> {
    remaining: &'a [u8],
    mode: ReadMode,
}

impl ReadMode {
    fn error(self, message: &'static str) -> Error {
        if self == Self::Resource {
            Error::runtime(message)
        } else {
            invalid_payload()
        }
    }

    fn incomplete(self) -> Error {
        self.error("msgpack format data is incomplete")
    }
}

pub(super) fn unpack_resource(lua: &Lua, bytes: &[u8], limit: usize) -> mlua::Result<MultiValue> {
    const MAX_RESULTS: usize = 4096;

    let mut reader = Reader {
        remaining: bytes,
        mode: ReadMode::Resource,
    };
    let mut values = MultiValue::new();
    loop {
        if values.len() == MAX_RESULTS {
            return Err(Error::runtime(
                "MessagePack unpack result count exceeds the limit",
            ));
        }
        values.push_back(reader.value(lua, 0)?);
        if reader.remaining.is_empty() || values.len() == limit {
            return Ok(values);
        }
    }
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> mlua::Result<&'a [u8]> {
        let (value, remaining) = self
            .remaining
            .split_at_checked(length)
            .ok_or_else(|| self.mode.incomplete())?;
        self.remaining = remaining;
        Ok(value)
    }

    fn fixed<const N: usize>(&mut self) -> mlua::Result<[u8; N]> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.take(N)?);
        Ok(bytes)
    }

    fn value(&mut self, lua: &Lua, depth: usize) -> mlua::Result<Value> {
        if depth > MAX_DEPTH {
            return Err(self
                .mode
                .error("MessagePack unpack nesting exceeds the limit"));
        }
        let [tag] = self.fixed()?;
        let marker = Marker::from_u8(tag);
        Ok(match marker {
            Marker::Null => Value::Nil,
            Marker::False => Value::Boolean(false),
            Marker::True => Value::Boolean(true),
            Marker::FixPos(value) => Value::Integer(i64::from(value)),
            Marker::FixNeg(value) => Value::Integer(i64::from(value)),
            Marker::U8 => Value::Integer(i64::from(u8::from_be_bytes(self.fixed()?))),
            Marker::U16 => Value::Integer(i64::from(u16::from_be_bytes(self.fixed()?))),
            Marker::U32 => Value::Integer(i64::from(u32::from_be_bytes(self.fixed()?))),
            Marker::U64 => {
                let value = u64::from_be_bytes(self.fixed()?);
                if self.mode == ReadMode::Resource && value > i64::MAX as u64 {
                    Value::Number(value as f64)
                } else {
                    Value::Integer(value as i64)
                }
            }
            Marker::I64 => Value::Integer(i64::from_be_bytes(self.fixed()?)),
            Marker::I8 => Value::Integer(i64::from(i8::from_be_bytes(self.fixed()?))),
            Marker::I16 => Value::Integer(i64::from(i16::from_be_bytes(self.fixed()?))),
            Marker::I32 => Value::Integer(i64::from(i32::from_be_bytes(self.fixed()?))),
            Marker::F32 => Value::Number(f64::from(f32::from_be_bytes(self.fixed()?))),
            Marker::F64 => Value::Number(f64::from_be_bytes(self.fixed()?)),
            Marker::FixStr(length) => self.string(lua, usize::from(length))?,
            Marker::Str8 | Marker::Bin8 => {
                let length = usize::from(u8::from_be_bytes(self.fixed()?));
                self.string(lua, length)?
            }
            Marker::Str16 | Marker::Bin16 => {
                let length = usize::from(u16::from_be_bytes(self.fixed()?));
                self.string(lua, length)?
            }
            Marker::Str32 | Marker::Bin32 => {
                let length = u32::from_be_bytes(self.fixed()?) as usize;
                self.string(lua, length)?
            }
            Marker::FixArray(length) => self.array(lua, usize::from(length), depth + 1)?,
            Marker::Array16 => {
                let length = usize::from(u16::from_be_bytes(self.fixed()?));
                self.array(lua, length, depth + 1)?
            }
            Marker::Array32 => {
                let length = u32::from_be_bytes(self.fixed()?) as usize;
                self.array(lua, length, depth + 1)?
            }
            Marker::FixMap(length) => self.map(lua, usize::from(length), depth + 1)?,
            Marker::Map16 => {
                let length = usize::from(u16::from_be_bytes(self.fixed()?));
                self.map(lua, length, depth + 1)?
            }
            Marker::Map32 => {
                let length = u32::from_be_bytes(self.fixed()?) as usize;
                self.map(lua, length, depth + 1)?
            }
            Marker::FixExt1 => self.extension(lua, 1)?,
            Marker::FixExt2 => self.extension(lua, 2)?,
            Marker::FixExt4 => self.extension(lua, 4)?,
            Marker::FixExt8 => self.extension(lua, 8)?,
            Marker::FixExt16 => self.extension(lua, 16)?,
            Marker::Ext8 => {
                let length = usize::from(u8::from_be_bytes(self.fixed()?));
                self.extension(lua, length)?
            }
            Marker::Ext16 => {
                let length = usize::from(u16::from_be_bytes(self.fixed()?));
                self.extension(lua, length)?
            }
            Marker::Ext32 => {
                let length = u32::from_be_bytes(self.fixed()?) as usize;
                self.extension(lua, length)?
            }
            Marker::Reserved => return Err(self.mode.error("msgpack format data is invalid")),
        })
    }

    fn extension(&mut self, lua: &Lua, length: usize) -> mlua::Result<Value> {
        let tag = i8::from_be_bytes(self.fixed()?);
        let payload = self.take(length)?;
        match tag {
            FUNCTION_REF | LOCAL_FUNCTION_REF if self.mode != ReadMode::State => {
                references::decode_callable(lua, payload)
            }
            20..=23 => {
                let vector = Vector::from_bytes(tag, payload).ok_or_else(|| {
                    if self.mode == ReadMode::Resource {
                        let expected = match tag {
                            20 => 8,
                            21 => 12,
                            _ => 16,
                        };
                        Error::runtime(format!(
                            "msgpack vector: expected <{length}> actual <{expected}>"
                        ))
                    } else {
                        invalid_payload()
                    }
                })?;
                lua.create_userdata(vector).map(Value::UserData)
            }
            _ if self.mode == ReadMode::Resource => lua.create_string(payload).map(Value::String),
            _ => Err(invalid_payload()),
        }
    }

    fn string(&mut self, lua: &Lua, length: usize) -> mlua::Result<Value> {
        lua.create_string(self.take(length)?).map(Value::String)
    }

    fn array(&mut self, lua: &Lua, count: usize, depth: usize) -> mlua::Result<Value> {
        if count > self.remaining.len() {
            return Err(self.mode.incomplete());
        }
        let entries = lua.create_table_with_capacity(count, 0)?;
        for index in 1..=count {
            entries.raw_set(index, self.value(lua, depth)?)?;
        }
        Ok(Value::Table(entries))
    }

    fn map(&mut self, lua: &Lua, count: usize, depth: usize) -> mlua::Result<Value> {
        if count > self.remaining.len() / 2 {
            return Err(self.mode.incomplete());
        }
        let entries = if self.mode == ReadMode::Resource {
            lua.create_table()?
        } else {
            lua.create_table_with_capacity(0, count)?
        };
        for _ in 0..count {
            let key = self.value(lua, depth)?;
            let value = self.value(lua, depth)?;
            if self.mode == ReadMode::Resource {
                if matches!(key, Value::Nil) {
                    continue;
                }
                if matches!(key, Value::Number(number) if number.is_nan()) {
                    return Err(Error::runtime("table index is NaN"));
                }
            }
            entries.raw_set(key, value)?;
        }
        Ok(Value::Table(entries))
    }
}

pub(super) fn unpack(lua: &Lua, bytes: &[u8]) -> mlua::Result<Value> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid_payload());
    }
    if bytes.is_empty() {
        return Ok(Value::Nil);
    }
    Reader {
        remaining: bytes,
        mode: ReadMode::Transfer,
    }
    .value(lua, 0)
}

pub(super) fn pack_state(value: Value) -> mlua::Result<Vec<u8>> {
    let mut writer = Writer::default();
    writer.value(value, 0)?;
    Ok(writer.bytes)
}

pub(super) fn unpack_state(lua: &Lua, bytes: &[u8]) -> mlua::Result<Value> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid_payload());
    }
    let mut reader = Reader {
        remaining: bytes,
        mode: ReadMode::State,
    };
    let value = reader.value(lua, 0)?;
    if !reader.remaining.is_empty() {
        return Err(invalid_payload());
    }
    Ok(value)
}

pub(super) fn unpack_network(lua: &Lua, bytes: &[u8]) -> mlua::Result<(Table, usize)> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid_payload());
    }
    let mut reader = Reader {
        remaining: bytes,
        mode: ReadMode::State,
    };
    let count = match Marker::from_u8(reader.fixed::<1>()?[0]) {
        Marker::FixArray(count) => usize::from(count),
        Marker::Array16 => usize::from(u16::from_be_bytes(reader.fixed()?)),
        Marker::Array32 => u32::from_be_bytes(reader.fixed()?) as usize,
        _ => return Err(invalid_payload()),
    };
    let Value::Table(args) = reader.array(lua, count, 1)? else {
        unreachable!("array reader returns a Lua table");
    };
    if !reader.remaining.is_empty() {
        return Err(invalid_payload());
    }
    Ok((args, count))
}

pub(super) fn unpack_values(lua: &Lua, bytes: &[u8]) -> mlua::Result<MultiValue> {
    let Value::Table(values) = unpack(lua, bytes)? else {
        return Err(Error::runtime("expected a MessagePack table"));
    };
    (1..=values.raw_len())
        .map(|index| values.raw_get::<Value>(index))
        .collect()
}

pub(super) fn pack_results(lua: &Lua, values: MultiValue) -> mlua::Result<Vec<u8>> {
    let entries = lua.create_table_with_capacity(values.len(), 0)?;
    for (index, value) in values.into_iter().enumerate() {
        entries.raw_set(index + 1, value)?;
    }
    let mut writer = Writer {
        lua: Some(lua),
        ..Writer::default()
    };
    writer.value(Value::Table(entries), 0)?;
    Ok(writer.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_cycles_and_rejects_truncated_values() -> mlua::Result<()> {
        let lua = Lua::new();
        let cycle = lua.create_table()?;
        cycle.raw_set(1, &cycle)?;
        let args = MultiValue::from_vec(vec![Value::Table(cycle)]);
        assert!(pack(args).is_err());
        assert!(unpack(&lua, &[0x92, 0x01]).is_err());
        assert!(unpack(&lua, &[0x91, 0xa2, b'x']).is_err());
        Ok(())
    }
}
