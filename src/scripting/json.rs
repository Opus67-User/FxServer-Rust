use super::natives::vectors::Vector;
use mlua::{Error, Function, Lua, LuaString, Result, Table, Value, Variadic};
use serde_json::{Value as Json, value::RawValue};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    rc::Rc,
};

pub(super) struct DecodeLimit(pub(super) usize);

const MAX_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 64;
const SPARSE_ARRAY_INDEX_CUTOFF: i64 = 11;

pub(super) fn register(lua: &Lua) -> Result<()> {
    let json = lua.create_table()?;
    let object_meta = lua.create_table_from([("__jsontype", "object")])?;
    let array_meta = lua.create_table_from([("__jsontype", "array")])?;
    let settings = lua.create_table_from([
        ("pretty", false),
        ("sort_keys", false),
        ("single_line", false),
        ("vectorarray", false),
        ("empty_table_as_array", true),
        ("with_hole", true),
        ("null", true),
    ])?;
    settings.raw_set("decoder_preset", "default")?;
    let get_settings = settings.clone();
    json.raw_set(
        "getoption",
        lua.create_function(move |_, name: LuaString| {
            get_settings.raw_get::<Value>(option_key(&name, "getoption")?)
        })?,
    )?;
    let set_settings = settings.clone();
    json.raw_set(
        "setoption",
        lua.create_function(move |_, (name, value): (LuaString, Value)| {
            let key = option_key(&name, "setoption")?;
            if key == "decoder_preset" {
                let preset = match &value {
                    Value::Nil => "default",
                    Value::String(preset) if preset.as_bytes().as_ref() == b"default" => "default",
                    Value::String(preset) if preset.as_bytes().as_ref() == b"extended" => {
                        "extended"
                    }
                    _ => {
                        return Err(Error::runtime(
                            "bad argument #2 to 'setoption' (expected 'default' or 'extended')",
                        ));
                    }
                };
                return set_settings.raw_set(key, preset);
            }
            let Value::Boolean(value) = value else {
                let kind = match value {
                    Value::Integer(_) | Value::Number(_) => "number",
                    value => value.type_name(),
                };
                return Err(Error::runtime(format!(
                    "bad argument #2 to 'setoption' (boolean expected, got {kind})"
                )));
            };
            set_settings.raw_set(key, value)
        })?,
    )?;

    for (name, check_name, meta) in [
        ("object", "isobject", object_meta.clone()),
        ("array", "isarray", array_meta.clone()),
    ] {
        json.raw_set(
            check_name,
            lua.create_function(move |_, value: Value| {
                Ok(matches!(value, Value::Table(table) if has_type(&table, name)?))
            })?,
        )?;
        json.raw_set(
            name,
            lua.create_function(move |lua, value: Value| {
                let table = match value {
                    Value::Nil => lua.create_table()?,
                    Value::Table(table) => table,
                    _ => {
                        return Err(Error::runtime(format!(
                            "bad argument #1 to 'json.{name}' (optional table excepted)"
                        )));
                    }
                };
                set_metatable(&table, Some(&meta))?;
                Ok(table)
            })?,
        )?;
    }

    let return_null: Function = lua
        .load("local function null() return null end return null")
        .set_mode(mlua::chunk::ChunkMode::Text)
        .eval()?;
    json.raw_set("null", return_null.clone())?;
    let decode_settings = settings.clone();
    let null_sentinel = return_null.clone();
    json.raw_set(
        "decode",
        lua.create_function(
            move |lua, (input, position, args): (Value, Option<i64>, Variadic<Value>)| {
                let null = match args.first() {
                    Some(value) => value.clone(),
                    None if decode_settings.raw_get::<bool>("null")? => Value::Nil,
                    None => Value::Function(null_sentinel.clone()),
                };
                decode(
                    lua,
                    input,
                    position,
                    null,
                    (args.get(1), args.get(2)),
                    (&object_meta, &array_meta),
                    decode_settings
                        .raw_get::<LuaString>("decoder_preset")?
                        .as_bytes()
                        .as_ref()
                        == b"extended",
                )
            },
        )?,
    )?;
    json.raw_set(
        "encode",
        lua.create_function(move |lua, (value, options): (Value, Option<Table>)| {
            let option = |name| -> Result<Option<bool>> {
                match &options {
                    Some(table) => table.raw_get(name),
                    None => Ok(None),
                }
            };
            let pretty = match option("pretty")? {
                Some(value) => value,
                None => option("indent")?.unwrap_or(settings.raw_get("pretty")?),
            };
            let mut encoder = Encoder {
                lua,
                output: Vec::new(),
                object_budget: MAX_BYTES,
                null: &return_null,
                sort_keys: option("sort_keys")?.unwrap_or(settings.raw_get("sort_keys")?),
                key_order: match &options {
                    Some(options) => KeyOrder::read(lua, options.raw_get("keyorder")?)?,
                    None => Rc::default(),
                },
                pretty,
                single_line_arrays: option("single_line")?
                    .unwrap_or(settings.raw_get("single_line")?),
                vector_arrays: option("vectorarray")?.unwrap_or(settings.raw_get("vectorarray")?),
                empty_table_as_array: option("empty_table_as_array")?
                    .unwrap_or(settings.raw_get("empty_table_as_array")?),
                with_hole: option("with_hole")?.unwrap_or(settings.raw_get("with_hole")?),
            };
            encoder.encode(value, 0)?;
            lua.create_string(encoder.output)
        })?,
    )?;
    lua.globals().raw_set("json", json)
}

fn option_key(name: &LuaString, function: &str) -> Result<&'static str> {
    Ok(match name.as_bytes().as_ref() {
        b"pretty" | b"indent" => "pretty",
        b"sort_keys" => "sort_keys",
        b"single_line" => "single_line",
        b"vectorarray" => "vectorarray",
        b"empty_table_as_array" => "empty_table_as_array",
        b"with_hole" => "with_hole",
        b"null" => "null",
        b"decoder_preset" => "decoder_preset",
        _ => {
            return Err(Error::runtime(format!(
                "bad argument #1 to '{function}' (invalid option '{}')",
                name.to_string_lossy()
            )));
        }
    })
}

fn set_metatable(table: &Table, meta: Option<&Table>) -> Result<()> {
    if let Some(meta) = meta
        && !matches!(meta.raw_get::<Value>("__gc")?, Value::Nil)
    {
        return Err(Error::runtime("Lua table finalizers are disabled"));
    }
    table.set_metatable(meta.cloned())
}

fn decode(
    lua: &Lua,
    input: Value,
    position: Option<i64>,
    null: Value,
    metas: (Option<&Value>, Option<&Value>),
    default_metas: (&Table, &Table),
    extended: bool,
) -> Result<Variadic<Value>> {
    let input = match input {
        Value::Nil => None,
        value => {
            let kind = value.type_name();
            Some(lua.coerce_string(value)?.ok_or_else(|| {
                Error::runtime(format!(
                    "bad argument #1 to 'decode' (string expected, got {kind})"
                ))
            })?)
        }
    };
    let bytes = input.as_ref().map(mlua::LuaString::as_bytes);
    let bytes = bytes.as_deref().unwrap_or_default();
    if bytes.len()
        > lua
            .app_data_ref::<DecodeLimit>()
            .map_or(MAX_BYTES, |limit| limit.0)
    {
        return Err(Error::runtime("JSON input exceeds the byte limit"));
    }
    let start = position.unwrap_or(1);
    let offset = usize::try_from(start.saturating_sub(1))
        .ok()
        .filter(|offset| start > 0 && (*offset < bytes.len() || *offset == 0))
        .ok_or_else(|| Error::runtime("invalid position"))?;
    let input = bytes[offset..]
        .split(|byte| *byte == 0)
        .next()
        .unwrap_or_default();
    let (input, comment_issue) = if extended {
        remove_comments(input)
    } else {
        (Cow::Borrowed(input), None)
    };
    let metas = (
        decode_metatable(metas.0, default_metas.0)?,
        decode_metatable(metas.1, default_metas.1)?,
    );
    let value = match input.trim_ascii() {
        b"NaN" => Value::Number(f64::NAN),
        b"Infinity" | b"Inf" => Value::Number(f64::INFINITY),
        b"-Infinity" | b"-Inf" => Value::Number(f64::NEG_INFINITY),
        _ => {
            let parsed = parse_json(&input);
            let extensions = if extended || parsed.is_err() {
                DecodeExtensions::scan(&input, extended)
            } else {
                None
            };
            if let Some(extensions) = extensions {
                let normalized = remove_trailing_commas(&extensions.normalized);
                if let Err(error) = serde_json::from_slice::<Json>(&normalized) {
                    return decode_error_at(
                        lua,
                        &normalized,
                        error,
                        extensions.issue,
                        comment_issue,
                    );
                }
                let raw: &RawValue =
                    serde_json::from_slice(&normalized).map_err(Error::external)?;
                extensions.decode(lua, raw, &normalized, &null, metas, 0)?
            } else {
                match parsed {
                    Ok(value) => decode_value(lua, value, &null, metas, 0)?,
                    Err(error) => return decode_error_at(lua, &input, error, None, comment_issue),
                }
            }
        }
    };
    Ok(Variadic::from(vec![
        value,
        Value::Integer(input.len() as i64 + 1),
    ]))
}

fn remove_comments(input: &[u8]) -> (Cow<'_, [u8]>, Option<usize>) {
    let mut normalized = Cow::Borrowed(input);
    let mut quoted = false;
    let mut escaped = false;
    let mut index = 0;
    while let Some(&byte) = input.get(index) {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else if byte == b'"' {
            quoted = true;
        } else if byte == b'/' {
            let end = match input.get(index + 1) {
                Some(b'/') => input[index + 2..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(input.len(), |length| index + 2 + length),
                Some(b'*') => {
                    let Some(length) = input[index + 2..].windows(2).position(|pair| pair == b"*/")
                    else {
                        return (normalized, Some(index));
                    };
                    index + length + 4
                }
                _ => {
                    index += 1;
                    continue;
                }
            };
            for byte in &mut normalized.to_mut()[index..end] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
            index = end;
            continue;
        }
        index += 1;
    }
    (normalized, None)
}

fn parse_json(input: &[u8]) -> serde_json::Result<Json> {
    let first = serde_json::from_slice(input);
    if !matches!(&first, Err(error) if error.to_string().starts_with("trailing comma at line ")) {
        return first;
    }

    serde_json::from_slice(&remove_trailing_commas(input))
}

fn remove_trailing_commas(input: &[u8]) -> Vec<u8> {
    let mut normalized = input.to_vec();
    let mut quoted = false;
    let mut escaped = false;
    let mut previous = None;
    let mut trailing_candidate = None;
    for (index, &byte) in input.iter().enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
                previous = Some(index);
                trailing_candidate = None;
            }
            continue;
        }
        if matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
            continue;
        }
        if let Some(comma) = trailing_candidate
            && matches!(byte, b']' | b'}')
        {
            normalized[comma] = b' ';
        }
        trailing_candidate = (byte == b','
            && previous.is_some_and(|last| !matches!(input[last], b',' | b'[' | b'{' | b':')))
        .then_some(index);
        quoted = byte == b'"';
        previous = Some(index);
    }
    normalized
}

struct DecodeIssue {
    start: usize,
    offset: usize,
    message: &'static str,
    in_string: bool,
}

struct DecodeExtensions {
    normalized: Vec<u8>,
    values: BTreeMap<usize, f64>,
    strings: BTreeMap<usize, Vec<u8>>,
    issue: Option<DecodeIssue>,
}

impl DecodeExtensions {
    fn scan(input: &[u8], full_precision: bool) -> Option<Self> {
        let mut result = None;
        let init = || Self {
            normalized: input.to_vec(),
            values: BTreeMap::new(),
            strings: BTreeMap::new(),
            issue: None,
        };
        let mut previous = None;
        let mut offset = 0;
        while let Some(&byte) = input.get(offset) {
            if byte == b'"' {
                match decode_quoted_bytes(&input[offset..]) {
                    Ok((length, bytes)) => {
                        if std::str::from_utf8(&bytes).is_err() {
                            let extensions = result.get_or_insert_with(&init);
                            extensions.normalized[offset + 1..offset + length - 1].fill(b' ');
                            extensions.strings.insert(offset, bytes);
                        }
                        previous = Some(byte);
                        offset += length;
                        continue;
                    }
                    Err((at, message)) => {
                        let extensions = result.get_or_insert_with(&init);
                        extensions.normalized[offset] = b'?';
                        extensions.issue = Some(DecodeIssue {
                            start: offset,
                            offset: offset + at,
                            message,
                            in_string: true,
                        });
                        break;
                    }
                }
            } else if !byte.is_ascii_whitespace() {
                if matches!(previous, None | Some(b'[' | b',' | b':'))
                    && let Some(number) = non_finite_token(&input[offset..])
                {
                    let extensions = result.get_or_insert_with(&init);
                    match number {
                        Ok((length, value)) => {
                            extensions.normalized[offset] = b'0';
                            extensions.normalized[offset + 1..offset + length].fill(b' ');
                            extensions.values.insert(offset, value);
                            offset += length;
                            previous = Some(b'0');
                            continue;
                        }
                        Err(length) => {
                            extensions.normalized[offset] = b'?';
                            extensions.issue = Some(DecodeIssue {
                                start: offset,
                                offset: offset + length,
                                message: "Invalid value.",
                                in_string: false,
                            });
                            break;
                        }
                    }
                }
                if full_precision && matches!(byte, b'-' | b'0'..=b'9') {
                    let length = input[offset..]
                        .iter()
                        .take_while(|&&byte| {
                            matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                        })
                        .count();
                    let numeric = &input[offset..offset + length];
                    if numeric
                        .iter()
                        .any(|byte| matches!(byte, b'.' | b'e' | b'E'))
                        && let Some(number) = std::str::from_utf8(numeric)
                            .ok()
                            .and_then(|text| text.parse::<f64>().ok())
                    {
                        result
                            .get_or_insert_with(&init)
                            .values
                            .insert(offset, number);
                    }
                    offset += length;
                    previous = Some(b'0');
                    continue;
                }
                previous = Some(byte);
            }
            offset += 1;
        }
        result
    }

    fn decode(
        &self,
        lua: &Lua,
        raw: &RawValue,
        input: &[u8],
        null: &Value,
        metas: (&Table, &Table),
        depth: usize,
    ) -> Result<Value> {
        if depth >= MAX_DEPTH {
            return Err(Error::runtime("maximum table nesting depth exceeded"));
        }
        let text = raw.get();
        let start = text.as_ptr() as usize - input.as_ptr() as usize;
        if let Some(&number) = self.values.get(&start) {
            return Ok(Value::Number(number));
        }
        if let Some(bytes) = self.strings.get(&start) {
            return Ok(Value::String(lua.create_string(bytes)?));
        }
        if self
            .values
            .range(start..start + text.len())
            .next()
            .is_none()
            && self
                .strings
                .range(start..start + text.len())
                .next()
                .is_none()
        {
            let value = serde_json::from_str(text).map_err(Error::external)?;
            return decode_value(lua, value, null, metas, depth);
        }
        if text.starts_with('[') {
            let entries: Vec<&RawValue> = serde_json::from_str(text).map_err(Error::external)?;
            let table = lua.create_table_with_capacity(entries.len(), 0)?;
            for (index, value) in entries.into_iter().enumerate() {
                table.raw_set(
                    index + 1,
                    self.decode(lua, value, input, null, metas, depth + 1)?,
                )?;
            }
            set_metatable(&table, Some(metas.1))?;
            Ok(Value::Table(table))
        } else {
            let table = lua.create_table()?;
            let mut rest = text[1..].trim_start();
            while !rest.starts_with('}') {
                let (key, after_key) = read_raw_value(rest)?;
                let value_start = after_key
                    .trim_start()
                    .strip_prefix(':')
                    .ok_or_else(|| Error::runtime("expected JSON object colon"))?;
                let (value, after_value) = read_raw_value(value_start)?;
                let key = self.decode(lua, key, input, null, metas, depth)?;
                table.raw_set(key, self.decode(lua, value, input, null, metas, depth + 1)?)?;
                rest = after_value.trim_start();
                if let Some(after_comma) = rest.strip_prefix(',') {
                    rest = after_comma.trim_start();
                }
            }
            set_metatable(&table, Some(metas.0))?;
            Ok(Value::Table(table))
        }
    }
}

fn read_raw_value(input: &str) -> Result<(&RawValue, &str)> {
    let mut values = serde_json::Deserializer::from_str(input).into_iter::<&RawValue>();
    let value = values
        .next()
        .transpose()
        .map_err(Error::external)?
        .ok_or_else(|| Error::runtime("expected JSON object entry"))?;
    Ok((value, &input[values.byte_offset()..]))
}

fn decode_quoted_bytes(
    input: &[u8],
) -> std::result::Result<(usize, Vec<u8>), (usize, &'static str)> {
    let mut bytes = Vec::new();
    let mut index = 1;
    while let Some(&byte) = input.get(index) {
        match byte {
            b'"' => return Ok((index + 1, bytes)),
            0..=31 => return Err((index, "Invalid encoding in string.")),
            b'\\' => {
                let at = index;
                index += 1;
                let escaped = match input.get(index) {
                    Some(b'"' | b'/' | b'\\') => input[index],
                    Some(b'b') => 8,
                    Some(b'f') => 12,
                    Some(b'n') => b'\n',
                    Some(b'r') => b'\r',
                    Some(b't') => b'\t',
                    Some(b'u') => {
                        let mut code = parse_hex_escape(input, at)?;
                        index += 5;
                        if (0xd800..=0xdbff).contains(&code) {
                            if !input[index..].starts_with(b"\\u") {
                                return Err((at, "The surrogate pair in string is invalid."));
                            }
                            let low = parse_hex_escape(input, index)?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err((at, "The surrogate pair in string is invalid."));
                            }
                            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                            index += 6;
                        }
                        if let Some(character) = char::from_u32(code) {
                            bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
                        } else {
                            bytes.extend_from_slice(&[
                                (0xe0 | (code >> 12)) as u8,
                                (0x80 | ((code >> 6) & 0x3f)) as u8,
                                (0x80 | (code & 0x3f)) as u8,
                            ]);
                        }
                        continue;
                    }
                    _ => return Err((at, "Invalid escape character in string.")),
                };
                bytes.push(escaped);
            }
            _ => bytes.push(byte),
        }
        index += 1;
    }
    Err((index, "Missing a closing quotation mark in string."))
}

fn parse_hex_escape(input: &[u8], at: usize) -> std::result::Result<u32, (usize, &'static str)> {
    input
        .get(at + 2..at + 6)
        .and_then(|digits| {
            digits.iter().try_fold(0, |value, &digit| {
                Some((value << 4) | char::from(digit).to_digit(16)?)
            })
        })
        .ok_or((at, "Incorrect hex digit after \\u escape in string."))
}

fn non_finite_token(input: &[u8]) -> Option<std::result::Result<(usize, f64), usize>> {
    let unsigned = input.strip_prefix(b"-").unwrap_or(input);
    let sign_length = input.len() - unsigned.len();
    let (token, value): (&[u8], f64) = match unsigned.first()? {
        b'N' => (b"NaN", f64::NAN),
        b'I' => {
            let token: &[u8] = if unsigned.starts_with(b"Infi") {
                b"Infinity"
            } else {
                b"Inf"
            };
            (
                token,
                if sign_length == 0 {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                },
            )
        }
        _ => return None,
    };
    let matched = unsigned
        .iter()
        .zip(token)
        .take_while(|(a, b)| a == b)
        .count();
    Some(if matched == token.len() {
        Ok((sign_length + matched, value))
    } else {
        Err(sign_length + matched)
    })
}

fn decode_metatable<'a>(value: Option<&'a Value>, default: &'a Table) -> Result<&'a Table> {
    match value {
        None | Some(Value::Nil) => Ok(default),
        Some(Value::Table(table)) => Ok(table),
        _ => Err(Error::runtime("JSON metatable must be a table or nil")),
    }
}

fn has_type(table: &Table, name: &str) -> Result<bool> {
    let Some(meta) = table.metatable() else {
        return Ok(false);
    };
    Ok(
        matches!(meta.raw_get::<Value>("__jsontype")?, Value::String(tag) if tag.as_bytes().as_ref() == name.as_bytes()),
    )
}

fn decode_value(
    lua: &Lua,
    value: Json,
    null: &Value,
    metas: (&Table, &Table),
    depth: usize,
) -> Result<Value> {
    if depth >= MAX_DEPTH {
        return Err(Error::runtime("maximum table nesting depth exceeded"));
    }
    Ok(match value {
        Json::Null => null.clone(),
        Json::Bool(value) => Value::Boolean(value),
        Json::Number(value) => value.as_i64().map_or_else(
            || Value::Number(value.as_f64().expect("JSON numbers fit f64")),
            Value::Integer,
        ),
        Json::String(value) => Value::String(lua.create_string(value)?),
        Json::Array(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, value) in values.into_iter().enumerate() {
                table.raw_set(index + 1, decode_value(lua, value, null, metas, depth + 1)?)?;
            }
            set_metatable(&table, Some(metas.1))?;
            Value::Table(table)
        }
        Json::Object(values) => {
            let table = lua.create_table_with_capacity(0, values.len())?;
            for (key, value) in values {
                table.raw_set(key, decode_value(lua, value, null, metas, depth + 1)?)?;
            }
            set_metatable(&table, Some(metas.0))?;
            Value::Table(table)
        }
    })
}

fn decode_error_at(
    lua: &Lua,
    input: &[u8],
    error: serde_json::Error,
    issue: Option<DecodeIssue>,
    comment_issue: Option<usize>,
) -> Result<Variadic<Value>> {
    let line_start: usize = input
        .split_inclusive(|byte| *byte == b'\n')
        .take(error.line().saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    let offset = if error.is_eof() {
        input.len()
    } else {
        (line_start + error.column().saturating_sub(1)).min(input.len())
    };
    let detail = if error.is_eof()
        && matches!(
            input.trim_ascii_end().last(),
            Some(b'"' | b',' | b'{' | b'[')
        ) {
        let mut terminated = input.to_vec();
        terminated.push(b'?');
        serde_json::from_slice::<Json>(&terminated)
            .unwrap_err()
            .to_string()
    } else {
        error.to_string()
    };
    let description = detail
        .split_once(" at line ")
        .map_or(detail.as_str(), |(text, _)| text);
    let (offset, message) = if let Some(issue) = issue
        && issue.start == offset
        && (description == "expected value"
            || (issue.in_string && description == "key must be a string"))
    {
        (issue.offset, issue.message)
    } else if comment_issue == Some(offset) {
        (input.len(), "Unspecific syntax error.")
    } else if input.trim_ascii().is_empty() {
        (offset, "The document is empty.")
    } else if description == "number out of range" {
        let start = input[..offset]
            .iter()
            .rposition(|b| !matches!(b, b'0'..=b'9' | b'.' | b'+' | b'-' | b'e' | b'E'))
            .map_or(0, |i| i + 1);
        (start, "Number too big to be stored in double.")
    } else if matches!(description, "invalid number" | "EOF while parsing a value") {
        let prefix = &input[..offset];
        let message = match prefix {
            [.., b'0'..=b'9', b'e' | b'E'] | [.., b'0'..=b'9', b'e' | b'E', b'+' | b'-'] => {
                "Miss exponent in number."
            }
            [.., b'0'..=b'9', b'.'] => "Miss fraction part in number.",
            [before @ .., b'0'] if input.get(offset).is_some_and(u8::is_ascii_digit) => {
                match before
                    .trim_ascii_end()
                    .strip_suffix(b"-")
                    .unwrap_or(before)
                    .trim_ascii_end()
                    .last()
                {
                    None => "The document root must not be followed by other values.",
                    Some(b':') => "Missing a comma or '}' after an object member.",
                    _ => "Missing a comma or ']' after an array element.",
                }
            }
            _ => "Invalid value.",
        };
        (offset, message)
    } else {
        (
            offset,
            match description {
                "trailing characters" => "The document root must not be followed by other values.",
                "key must be a string" => "Missing a name for object member.",
                "expected `:`" => "Missing a colon after a name of object member.",
                "expected `,` or `}`" | "EOF while parsing an object" => {
                    "Missing a comma or '}' after an object member."
                }
                "expected `,` or `]`" | "EOF while parsing a list" => {
                    "Missing a comma or ']' after an array element."
                }
                "expected value" | "expected ident" => "Invalid value.",
                _ => description,
            },
        )
    };
    Ok(Variadic::from(vec![
        Value::Nil,
        Value::Integer(offset as i64),
        Value::String(lua.create_string(format!("{message} ({offset})"))?),
    ]))
}

#[derive(Default)]
struct KeyOrder {
    keys: Vec<(Value, mlua::LuaString)>,
    strings: HashSet<mlua::LuaString>,
}

impl KeyOrder {
    fn read(lua: &Lua, value: Value) -> Result<Rc<Self>> {
        let mut order = Self::default();
        if let Value::Table(keys) = value {
            for index in 1.. {
                let key = keys.raw_get::<Value>(index)?;
                match &key {
                    Value::Nil => break,
                    Value::String(key) => {
                        order.strings.insert(key.clone());
                    }
                    Value::Integer(_) | Value::Number(_) => {}
                    _ => return Err(key_order_error(&key)),
                }
                if order.keys.len() >= MAX_BYTES / 32 {
                    return Err(Error::runtime("JSON object exceeds the byte limit"));
                }
                let name = lua
                    .coerce_string(key.clone())?
                    .ok_or_else(|| key_order_error(&key))?;
                order.keys.push((key, name));
            }
        }
        Ok(Rc::new(order))
    }
}

fn key_order_error(key: &Value) -> Error {
    Error::runtime(format!(
        "type '{}' is not supported as a keyorder by JSON",
        key.type_name()
    ))
}

struct Encoder<'a> {
    lua: &'a Lua,
    output: Vec<u8>,
    null: &'a Function,
    sort_keys: bool,
    key_order: Rc<KeyOrder>,
    pretty: bool,
    single_line_arrays: bool,
    vector_arrays: bool,
    empty_table_as_array: bool,
    with_hole: bool,
    object_budget: usize,
}

impl Encoder<'_> {
    fn push(&mut self, text: &str) -> Result<()> {
        self.push_bytes(text.as_bytes())
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.output.len() + bytes.len() > MAX_BYTES {
            return Err(Error::runtime("JSON output exceeds the byte limit"));
        }
        self.output.extend_from_slice(bytes);
        Ok(())
    }

    fn string(&mut self, value: &[u8]) -> Result<()> {
        if value.len() > MAX_BYTES {
            return Err(Error::runtime("JSON string exceeds the byte limit"));
        }

        self.push("\"")?;
        for &byte in value {
            let character = char::from(byte);
            match character {
                '"' => self.push("\\\"")?,
                '\\' => self.push("\\\\")?,
                '\u{8}' => self.push("\\b")?,
                '\u{c}' => self.push("\\f")?,
                '\n' => self.push("\\n")?,
                '\r' => self.push("\\r")?,
                '\t' => self.push("\\t")?,
                '\0'..='\u{1f}' => self.push(&format!("\\u{:04X}", character as u32))?,
                _ => self.push_bytes(&[byte])?,
            }
        }
        self.push("\"")
    }

    fn encode(&mut self, value: Value, depth: usize) -> Result<()> {
        match value {
            Value::Nil => self.push("null"),
            Value::Boolean(value) => self.push(if value { "true" } else { "false" }),
            Value::Integer(value) => self.push(&value.to_string()),
            Value::Number(value) if value.is_nan() => self.push("NaN"),
            Value::Number(f64::INFINITY) => self.push("Infinity"),
            Value::Number(f64::NEG_INFINITY) => self.push("-Infinity"),
            Value::Number(value) => {
                self.push(&serde_json::to_string(&value).map_err(Error::external)?)
            }
            Value::String(value) => self.string(&value.as_bytes()),
            Value::Function(value) if &value == self.null => self.push("null"),
            Value::Table(table) => self.table(table, depth),
            Value::UserData(data) if data.is::<Vector>() => {
                let vector = *data.borrow::<Vector>()?;
                self.check_depth(depth)?;
                let components = vector
                    .components()
                    .map(|component| Value::Number(f64::from(component)));
                if self.vector_arrays {
                    return self.array(components.map(Ok), depth);
                }
                self.push("{")?;
                for (index, (key, component)) in
                    ["x", "y", "z", "w"].into_iter().zip(components).enumerate()
                {
                    self.member(index, key.as_bytes(), component, depth)?;
                }
                self.end_object(depth, true)
            }
            value => Err(Error::runtime(format!(
                "type '{}' is not supported by JSON",
                value.type_name()
            ))),
        }
    }

    fn newline(&mut self, depth: usize) -> Result<()> {
        self.push("\n")?;
        for _ in 0..depth {
            self.push("    ")?;
        }
        Ok(())
    }

    fn check_depth(&self, depth: usize) -> Result<()> {
        if depth >= MAX_DEPTH {
            return Err(Error::runtime("maximum table nesting depth exceeded"));
        }
        Ok(())
    }

    fn array(&mut self, values: impl Iterator<Item = Result<Value>>, depth: usize) -> Result<()> {
        let mut has_values = false;
        self.push("[")?;
        for (index, value) in values.enumerate() {
            has_values = true;
            if index > 0 {
                self.push(",")?;
            }
            if self.pretty {
                if !self.single_line_arrays {
                    self.newline(depth + 1)?;
                } else if index > 0 {
                    self.push(" ")?;
                }
            }
            self.encode(value?, depth + 1)?;
        }
        if has_values && self.pretty && !self.single_line_arrays {
            self.newline(depth)?;
        }
        self.push("]")
    }

    fn table(&mut self, table: Table, depth: usize) -> Result<()> {
        self.check_depth(depth)?;
        let mut last = 0;
        let mut present = 0;
        let mut array = true;
        table.for_each::<Value, Value>(|key, _| {
            if let Value::Integer(index @ 1..) = key {
                last = last.max(index);
                present += 1;
            } else {
                array = false;
            }
            Ok(())
        })?;
        let encode_as_array = array
            && if last == 0 {
                self.empty_table_as_array && !has_type(&table, "object")?
            } else {
                last == present
                    || (self.with_hole && (last < SPARSE_ARRAY_INDEX_CUTOFF || present >= last / 2))
            };
        if encode_as_array {
            return self.array((1..=last).map(|index| table.raw_get(index)), depth);
        }

        self.push("{")?;
        let order = match table.metatable() {
            Some(meta) => match meta.raw_get::<Value>("__jsonorder")? {
                Value::Nil => self.key_order.clone(),
                value => {
                    let value = match value {
                        Value::Function(callback) => callback.call::<Value>(table.clone())?,
                        value => value,
                    };
                    if !matches!(value, Value::Table(_)) {
                        return Err(Error::runtime("Invalid __jsonorder result"));
                    }
                    KeyOrder::read(self.lua, value)?
                }
            },
            None => self.key_order.clone(),
        };
        let mut written = 0;
        for (key, name) in &order.keys {
            self.object_budget = self
                .object_budget
                .checked_sub(32)
                .ok_or_else(|| Error::runtime("JSON object exceeds the byte limit"))?;
            let value = table.get::<Value>(key.clone())?;
            if !matches!(value, Value::Nil) {
                self.member(written, &name.as_bytes(), value, depth)?;
                written += 1;
            }
        }
        let mut entries = Vec::new();
        table.for_each::<Value, Value>(|key, value| {
            let key = match key {
                Value::String(key) if order.strings.contains(&key) => return Ok(()),
                Value::String(key) => key.as_bytes().to_vec(),
                Value::Integer(_) | Value::Number(_)
                    if self.sort_keys || !order.keys.is_empty() =>
                {
                    return Ok(());
                }
                Value::Integer(key) => key.to_string().into_bytes(),
                Value::Number(key) => key.to_string().into_bytes(),
                key => return Err(key_order_error(&key)),
            };
            self.object_budget = self
                .object_budget
                .checked_sub(key.len() + 32)
                .ok_or_else(|| Error::runtime("JSON object exceeds the byte limit"))?;
            entries.push((key, value));
            Ok(())
        })?;
        if self.sort_keys {
            entries.sort_by(|(left, _), (right, _)| left.cmp(right));
        }
        let nonempty = written != 0 || !entries.is_empty();
        for (index, (key, value)) in entries.into_iter().enumerate() {
            self.member(written + index, &key, value, depth)?;
        }
        self.end_object(depth, nonempty)
    }

    fn member(&mut self, index: usize, key: &[u8], value: Value, depth: usize) -> Result<()> {
        if index != 0 {
            self.push(",")?;
        }
        if self.pretty {
            self.newline(depth + 1)?;
        }
        self.string(key)?;
        self.push(if self.pretty { ": " } else { ":" })?;
        self.encode(value, depth + 1)
    }

    fn end_object(&mut self, depth: usize, nonempty: bool) -> Result<()> {
        if nonempty && self.pretty {
            self.newline(depth)?;
        }
        self.push("}")
    }
}
