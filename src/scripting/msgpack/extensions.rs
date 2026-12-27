use std::cell::Cell;

use mlua::{Error, Function, Lua, MultiValue, Result, Table, Value};

use crate::scripting::natives::references;

const MAX_EXTENSION_DEPTH: usize = 8;

#[derive(Default)]
struct ExtensionDepth(Cell<usize>);

fn guarded<T>(lua: &Lua, call: impl FnOnce() -> Result<T>) -> Result<T> {
    let state = lua
        .app_data_ref::<ExtensionDepth>()
        .expect("MessagePack extensions registered");
    let depth = state.0.get();
    if depth >= MAX_EXTENSION_DEPTH {
        return Err(Error::runtime(
            "MessagePack extension nesting exceeds the limit",
        ));
    }
    state.0.set(depth + 1);
    let result = call();
    state.0.set(depth);
    result
}

const REGISTRY: &str = "msgpack.extensions";

fn check_tag(tag: i64) -> Result<i8> {
    i8::try_from(tag).map_err(|_| Error::runtime("Invalid extension-type identifier"))
}

fn user_tag(tag: i64) -> Result<i8> {
    match check_tag(tag)? {
        20..=23 => Err(Error::runtime("Reserved extension-type identifier")),
        tag => Ok(tag),
    }
}

fn install(lua: &Lua, extension: &Table) -> Result<i8> {
    let id = extension.get::<Value>("__ext")?;
    let pack = extension.get::<Value>("__pack")?;
    let unpack = extension.get::<Value>("__unpack")?;
    if !matches!(id, Value::Integer(_) | Value::Number(_)) {
        return Err(Error::runtime("invalid extension-type identifier"));
    }
    let id = user_tag(lua.coerce_integer(id)?.unwrap_or(0))?;
    if !pack.is_function() || !unpack.is_function() {
        return Err(Error::runtime("missing pack/unpack metamethods."));
    }
    lua.named_registry_value::<Table>(REGISTRY)?
        .raw_set(id, extension)?;
    Ok(id)
}

fn check_kind(kind: &str) -> Result<()> {
    match kind {
        "nil" | "boolean" | "number" | "string" | "function" | "table" | "userdata"
        | "lightuserdata" | "thread" | "vector" => Ok(()),
        _ => Err(Error::runtime("Lua type")),
    }
}

pub(super) fn register(lua: &Lua, module: &Table) -> Result<()> {
    lua.set_app_data(ExtensionDepth::default());
    let registry = lua.create_table()?;
    lua.set_named_registry_value(REGISTRY, &registry)?;
    for tag in [10, 11] {
        let extension = lua.create_table()?;
        extension.raw_set("__ext", tag)?;
        extension.raw_set(
            "__pack",
            lua.create_function(|lua, value: Value| {
                references::encode_callable(lua, &value)?
                    .ok_or_else(|| Error::runtime("invalid function reference"))
            })?,
        )?;
        extension.raw_set(
            "__unpack",
            lua.create_function(|lua, payload: mlua::LuaString| {
                references::decode_callable(lua, &payload.as_bytes())
            })?,
        )?;
        registry.raw_set(tag, extension)?;
    }
    registry.raw_set("function", 10)?;
    module.raw_set(
        "extend",
        lua.create_function(|lua, extension: Table| {
            guarded(lua, || install(lua, &extension))?;
            Ok(extension)
        })?,
    )?;
    module.raw_set(
        "extend_get",
        lua.create_function(|lua, tag: i64| {
            lua.named_registry_value::<Table>(REGISTRY)?
                .raw_get::<Value>(check_tag(tag)?)
        })?,
    )?;
    module.raw_set(
        "extend_clear",
        lua.create_function(|lua, tags: MultiValue| {
            let registry = lua.named_registry_value::<Table>(REGISTRY)?;
            for tag in tags {
                let tag = lua
                    .coerce_integer(tag)?
                    .ok_or_else(|| Error::runtime("integer expected"))?;
                registry.raw_set(user_tag(tag)?, Value::Nil)?;
            }
            Ok(())
        })?,
    )?;
    module.raw_set(
        "gettype",
        lua.create_function(|lua, kind: String| {
            check_kind(&kind)?;
            let registry = lua.named_registry_value::<Table>(REGISTRY)?;
            match registry.raw_get::<Option<i8>>(kind)? {
                Some(tag) => registry.raw_get::<Value>(tag),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    module.raw_set(
        "settype",
        lua.create_function(|lua, (kind, mut args): (String, MultiValue)| {
            check_kind(&kind)?;
            let registry = lua.named_registry_value::<Table>(REGISTRY)?;
            let tag = match args.front() {
                Some(Value::Table(extension)) => guarded(lua, || install(lua, extension))?,
                Some(id @ (Value::Integer(_) | Value::Number(_))) => {
                    let tag = check_tag(lua.coerce_integer(id.clone())?.unwrap_or(0))?;
                    if !registry.contains_key(tag)? {
                        return Err(Error::runtime(
                            "attempting to associate to nil msgpack extension",
                        ));
                    }
                    tag
                }
                Some(Value::Nil) => {
                    registry.raw_set(kind, Value::Nil)?;
                    return Ok(MultiValue::new());
                }
                _ => return Err(Error::runtime("extension identifier or extension table")),
            };
            registry.raw_set(kind, tag)?;
            args.truncate(1);
            Ok(args)
        })?,
    )?;
    Ok(())
}

pub(in crate::scripting) fn decode(lua: &Lua, tag: i8, bytes: &[u8]) -> Result<Value> {
    let payload = lua.create_string(bytes)?;
    if let Some(registry) = lua.named_registry_value::<Option<Table>>(REGISTRY)?
        && let Some(extension) = registry.raw_get::<Option<Table>>(tag)?
    {
        return guarded(lua, || {
            let Value::Function(decode) = extension.get("__unpack")? else {
                return Err(Error::runtime("msgpack extension type: invalid decoder!"));
            };
            decode.call((payload, tag))
        });
    }
    Ok(Value::String(payload))
}

pub(in crate::scripting) const PROXY_TAGS: std::ops::RangeInclusive<i8> = 41..=42;

pub(in crate::scripting) fn encode_proxy(value: &Table) -> Result<Option<(i8, mlua::LuaString)>> {
    let Some(meta) = value.metatable() else {
        return Ok(None);
    };
    let Value::Integer(id) = meta.raw_get("__ext")? else {
        return Ok(None);
    };
    let Some(tag) = i8::try_from(id).ok().filter(|tag| PROXY_TAGS.contains(tag)) else {
        return Ok(None);
    };
    let pack: Function = meta.raw_get("__pack")?;
    Ok(Some((tag, pack.call((value, tag))?)))
}

pub(in crate::scripting) struct Encoding {
    pub tag: Option<i8>,
    pub bytes: mlua::LuaString,
}

pub(in crate::scripting) fn encode(lua: &Lua, value: &Value) -> Result<Option<Encoding>> {
    let registry = lua.named_registry_value::<Table>(REGISTRY)?;
    let mut tag = None;
    let mut encoder = None;
    if let Value::Table(table) = value {
        if !table.raw_get::<Value>("__cfx_functionReference")?.is_nil() {
            tag = Some(10);
        }
        if let Some(meta) = table.metatable() {
            if tag.is_none()
                && let Value::Integer(id) = meta.raw_get("__ext")?
            {
                tag = i8::try_from(id).ok();
            }
            if let Value::Function(pack) = meta.raw_get("__pack")? {
                encoder = Some(pack);
            }
        }
    }
    let encoder = if let Some(encoder) = encoder {
        encoder
    } else {
        let requested = tag.is_some();
        let kind = if matches!(value, Value::LightUserData(_)) {
            "lightuserdata"
        } else {
            value.type_name()
        };
        let Some(id) = tag.or(registry.raw_get::<Option<i8>>(kind)?) else {
            return Ok(None);
        };
        let Some(extension) = registry.raw_get::<Option<Table>>(id)? else {
            if requested {
                return Err(Error::runtime("msgpack extension type: not registered!"));
            }
            return Ok(None);
        };
        tag = Some(id);
        guarded(lua, || extension.get::<Function>("__pack"))
            .map_err(|_| Error::runtime("msgpack extension type: invalid encoder"))?
    };
    let id = tag.unwrap_or(0);
    let (result, raw) = guarded(lua, || encoder.call::<(Value, bool)>((value.clone(), id)))?;
    let Value::String(bytes) = result else {
        return Err(Error::runtime(format!(
            "invalid encoder result from encoder <{id}>"
        )));
    };
    if raw {
        tag = None;
    } else if tag.is_none() {
        return Err(Error::runtime(
            "unregistered extension identifier must return <encoding, true>",
        ));
    }
    Ok(Some(Encoding { tag, bytes }))
}
