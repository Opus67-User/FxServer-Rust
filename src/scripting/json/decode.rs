use std::{borrow::Cow, collections::BTreeMap, ffi::c_int};

use mlua::{Error, Function, LightUserData, Lua, Result, Table, Value, Variadic, ffi};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Value as Json, value::RawValue};

mod compact;

use super::{MAX_BYTES, MAX_DEPTH, set_metatable};

pub(super) fn decode(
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
    if bytes.len() > MAX_BYTES {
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
        _ if !extended && let Some(value) = push_value(lua, &input, &null, metas)? => value,
        _ => {
            let parsed = (!extended).then(|| parse_json(&input));
            let extensions = if parsed.as_ref().is_none_or(|value| value.is_err()) {
                DecodeExtensions::scan(&input, extended)
            } else {
                None
            };
            if let Some(extensions) = extensions {
                let normalized = remove_trailing_commas(&extensions.normalized);
                if let Err(error) = serde_json::from_slice::<Validated>(&normalized) {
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
                match parsed.unwrap_or_else(|| parse_json(&input)) {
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

fn push_value(
    lua: &Lua,
    input: &[u8],
    null: &Value,
    metas: (&Table, &Table),
) -> Result<Option<Value>> {
    let mut complete = false;
    let value = unsafe {
        lua.exec_raw((null, metas.0, metas.1), |state| {
            complete = compact::push_document(state, input, 1);
            ffi::lua_replace(state, 1);
            ffi::lua_settop(state, 1);
        })
    }?;
    Ok(complete.then_some(value))
}

unsafe extern "C-unwind" fn decode_plain(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let count = ffi::lua_gettop(state);
        let plain = *ffi::lua_touserdata(state, ffi::lua_upvalueindex(2)).cast::<bool>();
        if plain && count == 1 && ffi::lua_type(state, 1) == ffi::LUA_TSTRING {
            let mut length = 0;
            let text = ffi::lua_tolstring(state, 1, &mut length).cast::<u8>();
            ffi::lua_pushnil(state);
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(3));
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(4));
            if length <= MAX_BYTES
                && crate::watchdog::work("json.decode", || {
                    compact::push_document(state, std::slice::from_raw_parts(text, length), 2)
                })
            {
                ffi::lua_pushinteger(state, length as ffi::lua_Integer + 1);
                return 2;
            }
            ffi::lua_settop(state, 1);
        }
        ffi::lua_pushvalue(state, ffi::lua_upvalueindex(1));
        ffi::lua_insert(state, 1);
        ffi::lua_call(state, count, ffi::LUA_MULTRET);
        ffi::lua_gettop(state)
    }
}

pub(super) fn with_plain_path(
    lua: &Lua,
    general: Function,
    plain: LightUserData,
    metas: (&Table, &Table),
) -> Result<Function> {
    unsafe {
        lua.exec_raw((general, plain, metas.0, metas.1), |state| {
            ffi::lua_pushcclosure(state, decode_plain, 4);
        })
    }
}

struct Validated;

impl<'de> Deserialize<'de> for Validated {
    fn deserialize<D: Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        input.deserialize_any(Self)
    }
}

impl<'de> Visitor<'de> for Validated {
    type Value = Self;

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> std::result::Result<Self, A::Error> {
        while values.next_element::<Self>()?.is_some() {}
        Ok(self)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> std::result::Result<Self, A::Error> {
        while values.next_entry::<Self, Self>()?.is_some() {}
        Ok(self)
    }
}

#[test]
fn validation_matches_tree_errors_for_normalized_json() {
    for input in [
        br#"{"x\u0020y":[null,0,true,-1,1.25]}"#.to_vec(),
        br#"[0,{"key":"\uD800"}]"#.to_vec(),
        br#"[0,1e9999]"#.to_vec(),
        b"[0,\n{\"x\":}]".to_vec(),
        b"[0,\"\xff\"]".to_vec(),
        format!("{}0{}", "[".repeat(130), "]".repeat(130)).into_bytes(),
    ] {
        let expected = serde_json::from_slice::<Json>(&input)
            .err()
            .map(|e| e.to_string());
        let actual = serde_json::from_slice::<Validated>(&input)
            .err()
            .map(|e| e.to_string());
        assert_eq!(actual, expected);
    }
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
                            extensions.strings.insert(offset, bytes.into_owned());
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

    pub(super) fn decode(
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

type StringError = (usize, &'static str);

fn decode_quoted_bytes(input: &[u8]) -> std::result::Result<(usize, Cow<'_, [u8]>), StringError> {
    let mut index = 1;
    while let Some(&byte) = input.get(index) {
        match byte {
            b'"' => return Ok((index + 1, Cow::Borrowed(&input[1..index]))),
            0..=31 | b'\\' => break,
            _ => index += 1,
        }
    }
    let mut bytes = input[1..index].to_vec();
    while let Some(&byte) = input.get(index) {
        match byte {
            b'"' => return Ok((index + 1, Cow::Owned(bytes))),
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

#[test]
fn quoted_bytes_borrow_plain_strings_and_decode_escapes() {
    let (end, plain) = decode_quoted_bytes(br#""catalog",1"#).unwrap();
    assert_eq!(end, 9);
    assert!(matches!(plain, Cow::Borrowed(b"catalog")));
    let (end, escaped) = decode_quoted_bytes(br#""cat\u0061log",1"#).unwrap();
    assert_eq!(end, 14);
    assert_eq!(escaped.as_ref(), b"catalog");
    assert_eq!(
        decode_quoted_bytes(b"\"a\n"),
        Err((2, "Invalid encoding in string."))
    );
}

fn parse_hex_escape(input: &[u8], at: usize) -> std::result::Result<u32, StringError> {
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
