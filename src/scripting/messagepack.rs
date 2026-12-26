pub(super) mod packer;

use std::io::{self, Write};

use mlua::{Error, IntoLua, Lua, MultiValue, Table, Value};
use rmp::{Marker, encode};

use super::msgpack::{
    self, extensions,
    options::{Arrays, Numbers, Options, Strings},
};
use super::natives::{
    references,
    vectors::{Vector, type_name},
};

pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
const INCOMPLETE: &str = "msgpack format data is incomplete";
const MAX_DEPTH: usize = 32;
const RESOURCE_TABLE_DEPTH: usize = 16;
const FUNCTION_REF: i8 = 10;
const LOCAL_FUNCTION_REF: i8 = 11;

#[derive(Default)]
struct Writer<'a> {
    bytes: Vec<u8>,
    lua: Option<&'a Lua>,
    resource: Option<Options>,
    state: bool,
    local: bool,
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
        if self.resource.is_some()
            && depth >= RESOURCE_TABLE_DEPTH
            && matches!(value, Value::Table(_))
        {
            return encode::write_nil(self).map_err(|_| invalid_payload());
        }
        if let (Some(lua), Some(options)) = (self.lua, self.resource) {
            if let Value::Function(function) = &value
                && *function == msgpack::null(lua)?
            {
                return encode::write_nil(self).map_err(|_| invalid_payload());
            }
            if matches!(
                value,
                Value::Table(_) | Value::Function(_) | Value::Thread(_) | Value::LightUserData(_)
            ) || matches!(&value, Value::UserData(data) if !data.is::<Vector>())
            {
                if let Some(encoded) = extensions::encode(lua, &value)? {
                    let bytes = encoded.bytes.as_bytes();
                    return match encoded.tag {
                        Some(tag) => self.extension(tag, &bytes),
                        None => self.write_all(&bytes).map_err(|_| invalid_payload()),
                    };
                }
                if options.ignore_invalid && !value.is_table() {
                    return encode::write_nil(self).map_err(|_| invalid_payload());
                }
            }
        } else if let Some(lua) = self.lua
            && let Some(reference) = references::encode_callable(lua, &value)?
        {
            let tag = if self.local {
                LOCAL_FUNCTION_REF
            } else {
                FUNCTION_REF
            };
            return self.extension(tag, reference.as_bytes());
        }
        match value {
            Value::Function(_) if self.state && depth > 0 => {
                encode::write_nil(self).map_err(|_| invalid_payload())
            }
            Value::Nil => encode::write_nil(self).map_err(|_| invalid_payload()),
            Value::Boolean(value) => encode::write_bool(self, value).map_err(|_| invalid_payload()),
            Value::Integer(value) => {
                self.integer(value, self.resource.is_some_and(|o| !o.unsigned))
            }
            Value::Number(value) => match self.resource.map(|o| o.numbers) {
                Some(Numbers::Float) => {
                    encode::write_f32(self, value as f32).map_err(|_| invalid_payload())
                }
                Some(Numbers::Integer) => {
                    let integer = self
                        .lua
                        .unwrap()
                        .coerce_integer(Value::Number(value))?
                        .unwrap_or(0);
                    self.integer(integer, !self.resource.unwrap().unsigned)
                }
                _ => encode::write_f64(self, value).map_err(|_| invalid_payload()),
            },
            Value::String(value) => self.string(
                &value.as_bytes(),
                self.resource.map_or(Strings::Standard, |o| o.strings),
            ),
            Value::Table(value) => {
                if self.resource.is_none()
                    && let Some((tag, bytes)) = extensions::encode_proxy(&value)?
                {
                    return self.extension(tag, &bytes.as_bytes());
                }
                self.table(value, depth + 1)
            }
            Value::UserData(data) if data.is::<Vector>() => {
                let vector = *data.borrow::<Vector>()?;
                self.extension(vector.tag(), &vector.bytes())
            }
            other if self.resource.is_some() => Err(Error::runtime(format!(
                "type <{}> cannot be msgpack'd",
                type_name(&other)
            ))),
            other => Err(Error::runtime(format!(
                "unsupported script transfer value type: {}",
                type_name(&other)
            ))),
        }
    }

    fn integer(&mut self, value: i64, signed: bool) -> mlua::Result<()> {
        if !signed || value < 128 {
            encode::write_sint(self, value).map(|_| ())
        } else if let Ok(value) = i16::try_from(value) {
            encode::write_i16(self, value)
        } else if let Ok(value) = i32::try_from(value) {
            encode::write_i32(self, value)
        } else {
            encode::write_i64(self, value)
        }
        .map_err(|_| invalid_payload())
    }

    fn string(&mut self, bytes: &[u8], mode: Strings) -> mlua::Result<()> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid_payload());
        }
        if mode == Strings::Compat && (32..=u16::MAX as usize).contains(&bytes.len()) {
            self.write_all(&[Marker::Str16.to_u8()])
                .and_then(|()| self.write_all(&(bytes.len() as u16).to_be_bytes()))
                .map_err(|_| invalid_payload())?;
        } else if mode == Strings::Binary {
            encode::write_bin_len(self, bytes.len() as u32).map_err(|_| invalid_payload())?;
        } else {
            encode::write_str_len(self, bytes.len() as u32).map_err(|_| invalid_payload())?;
        }
        self.write_all(bytes).map_err(|_| invalid_payload())
    }

    fn extension(&mut self, tag: i8, bytes: &[u8]) -> mlua::Result<()> {
        encode::write_ext_meta(self, bytes.len() as u32, tag).map_err(|_| invalid_payload())?;
        self.write_all(bytes).map_err(|_| invalid_payload())
    }

    fn table(&mut self, table: Table, depth: usize) -> mlua::Result<()> {
        let mut count = 0;
        let mut indices = 0;
        let mut declared = 0;
        let mut length = 0;
        let mut array = true;
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair?;
            count += 1;
            match (key, value) {
                (Value::Integer(index), _) if index > 0 => {
                    indices += 1;
                    length = length.max(index as usize);
                }
                (Value::String(key), Value::Integer(size))
                    if self.resource.is_some() && key.as_bytes().as_ref() == b"n" && size > 0 =>
                {
                    declared = size as usize;
                    length = length.max(declared);
                }
                _ => array = false,
            }
        }
        let options = self.resource.unwrap_or_default();
        let dense = length == indices && (length > 0 || options.empty_array);
        let sparse = options.arrays == Arrays::Sparse
            && length > indices
            && (length <= 16 || length <= declared || indices >= length / 2);
        if array && options.arrays != Arrays::Map && (dense || sparse) {
            self.array(table, depth, length)
        } else {
            self.map(table, depth, count)
        }
    }

    fn array(&mut self, table: Table, depth: usize, length: usize) -> mlua::Result<()> {
        if length > MAX_BYTES - self.bytes.len() {
            return Err(invalid_payload());
        }
        encode::write_array_len(self, length as u32).map_err(|_| invalid_payload())?;
        for index in 1..=length {
            self.value(table.raw_get(index)?, depth)?;
        }
        Ok(())
    }

    fn map(&mut self, table: Table, depth: usize, count: usize) -> mlua::Result<()> {
        encode::write_map_len(self, count as u32).map_err(|_| invalid_payload())?;
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair?;
            self.value(key, depth)?;
            self.value(value, depth)?;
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

pub(super) fn pack_local(lua: &Lua, args: MultiValue) -> mlua::Result<Vec<u8>> {
    pack_in(
        Writer {
            lua: Some(lua),
            local: true,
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

pub(super) fn pack_resource(lua: &Lua, args: MultiValue, array: bool) -> mlua::Result<Vec<u8>> {
    if !array && args.is_empty() {
        return Err(Error::runtime(
            "bad argument #0 to 'pack' (MessagePack pack needs input)",
        ));
    }
    let mut writer = Writer {
        lua: Some(lua),
        resource: Some(Options::current(lua)),
        ..Writer::default()
    };
    if array {
        return pack_in(writer, args);
    }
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
    Sentinel,
}

struct Reader<'a> {
    remaining: &'a [u8],
    mode: ReadMode,
}

impl ReadMode {
    fn resource(self) -> bool {
        matches!(self, Self::Resource | Self::Sentinel)
    }

    fn error(self, message: &'static str) -> Error {
        if self.resource() {
            Error::runtime(message)
        } else {
            invalid_payload()
        }
    }

    fn incomplete(self) -> Error {
        self.error(INCOMPLETE)
    }
}

pub(super) fn unpack_resource(
    lua: &Lua,
    bytes: &[u8],
    limit: usize,
    next: Option<usize>,
) -> mlua::Result<MultiValue> {
    const MAX_RESULTS: usize = 4096;

    let mut reader = Reader {
        remaining: bytes,
        mode: if Options::current(lua).sentinel {
            ReadMode::Sentinel
        } else {
            ReadMode::Resource
        },
    };
    let mut values = MultiValue::new();
    loop {
        if values.len() == MAX_RESULTS {
            return Err(Error::runtime(
                "MessagePack unpack result count exceeds the limit",
            ));
        }
        let value = reader.value(lua, 0);
        if let Some(start) = next
            && matches!(&value, Err(Error::RuntimeError(message)) if message == INCOMPLETE)
        {
            let position = start + bytes.len() - reader.remaining.len();
            return Ok(MultiValue::from_vec(vec![
                Value::Integer(-(position as i64)),
                Value::Nil,
            ]));
        }
        values.push_back(value?);
        if reader.remaining.is_empty() || values.len() == limit {
            if let Some(start) = next {
                let position = if reader.remaining.is_empty() {
                    0
                } else {
                    start + bytes.len() - reader.remaining.len()
                };
                values.push_front(Value::Integer(position as i64));
            }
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
                if self.mode.resource() && value > i64::MAX as u64 {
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
        let bytes = self.take(length.checked_add(1).ok_or_else(invalid_payload)?)?;
        let tag = bytes[0] as i8;
        let payload = &bytes[1..];
        match tag {
            FUNCTION_REF | LOCAL_FUNCTION_REF if self.mode == ReadMode::Transfer => {
                references::decode_callable(lua, payload)
            }
            20..=23 => {
                let vector = Vector::from_bytes(tag, payload).ok_or_else(|| {
                    if self.mode.resource() {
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
                vector.into_lua(lua)
            }
            _ if self.mode.resource() || extensions::PROXY_TAGS.contains(&tag) => {
                extensions::decode(lua, tag, payload)
            }
            _ => Err(invalid_payload()),
        }
    }

    fn string(&mut self, lua: &Lua, length: usize) -> mlua::Result<Value> {
        lua.create_string(self.take(length)?).map(Value::String)
    }

    fn entry(&mut self, lua: &Lua, depth: usize) -> mlua::Result<Value> {
        let value = self.value(lua, depth)?;
        if self.mode == ReadMode::Sentinel && value.is_nil() {
            return msgpack::null(lua).map(Value::Function);
        }
        Ok(value)
    }

    fn array(&mut self, lua: &Lua, count: usize, depth: usize) -> mlua::Result<Value> {
        if count > self.remaining.len() && !self.mode.resource() {
            return Err(self.mode.incomplete());
        }
        let capacity = if count > self.remaining.len() {
            0
        } else {
            count
        };
        let entries = lua.create_table_with_capacity(capacity, 0)?;
        for index in 1..=count {
            entries.raw_set(index, self.entry(lua, depth)?)?;
        }
        Ok(Value::Table(entries))
    }

    fn map(&mut self, lua: &Lua, count: usize, depth: usize) -> mlua::Result<Value> {
        if count > self.remaining.len() / 2 && !self.mode.resource() {
            return Err(self.mode.incomplete());
        }
        let entries = if self.mode.resource() {
            lua.create_table()?
        } else {
            lua.create_table_with_capacity(0, count)?
        };
        for _ in 0..count {
            let key = self.entry(lua, depth)?;
            let value = self.value(lua, depth)?;
            if self.mode.resource() {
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
    let mut writer = Writer {
        state: true,
        ..Writer::default()
    };
    writer.value(value, 0)?;
    Ok(writer.bytes)
}

/// Reads a stored state bag value. Like FXServer, a damaged value reads as `nil`.
pub(super) fn read_state(lua: &Lua, bytes: &[u8]) -> mlua::Result<Value> {
    let mut reader = Reader {
        remaining: bytes,
        mode: ReadMode::State,
    };
    match reader.value(lua, 0) {
        Err(error) if !matches!(error, Error::MemoryError(_)) => Ok(Value::Nil),
        value => value,
    }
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
    fn damaged_state_bag_values_read_as_nil() -> mlua::Result<()> {
        let lua = Lua::new();
        for bytes in [b"\xc1".as_slice(), b"\x92\x01", b"", b"\xda\x00\x09ab"] {
            assert!(read_state(&lua, bytes)?.is_nil(), "{bytes:?}");
        }
        assert_eq!(read_state(&lua, b"\x01\x02")?, Value::Integer(1));
        Ok(())
    }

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
