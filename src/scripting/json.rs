mod decode;
mod encode;

use std::{cell::Cell, ffi::c_int};

use mlua::{Error, Function, LightUserData, Lua, LuaString, Result, Table, Value, Variadic};

use super::natives::vectors::location;
use decode::decode;
use encode::Style;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const NULL: &str = "json.null";

struct PlainPaths {
    encode_flags: Cell<c_int>,
    decode: Cell<bool>,
}

fn update_plain_paths(lua: &Lua, settings: &Table) -> Result<()> {
    let paths = lua
        .app_data_ref::<Box<PlainPaths>>()
        .expect("JSON options registered");
    paths.encode_flags.set(Style::read(settings, None)?.flags());
    paths.decode.set(
        settings.raw_get("null")? && settings.raw_get::<String>("decoder_preset")? == "default",
    );
    Ok(())
}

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
    let paths = Box::new(PlainPaths {
        encode_flags: Cell::new(0),
        decode: Cell::new(false),
    });
    let encode_flags = LightUserData(paths.encode_flags.as_ptr().cast());
    let plain_decode = LightUserData(paths.decode.as_ptr().cast());
    lua.set_app_data(paths);
    update_plain_paths(lua, &settings)?;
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
        lua.create_function(move |lua, (name, value): (LuaString, Value)| {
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
                set_settings.raw_set(key, preset)?;
                return update_plain_paths(lua, &set_settings);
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
            set_settings.raw_set(key, value)?;
            update_plain_paths(lua, &set_settings)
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

    let return_null = lua.create_function(|lua, ()| lua.named_registry_value::<Function>(NULL))?;
    lua.set_named_registry_value(NULL, &return_null)?;
    json.raw_set("null", return_null.clone())?;
    let decode_settings = settings.clone();
    let null_sentinel = return_null.clone();
    let metas = (object_meta.clone(), array_meta.clone());
    let general = lua.create_function(
        move |lua, (input, position, args): (Value, Option<i64>, Variadic<Value>)| {
            let null = match args.first() {
                Some(value) => value.clone(),
                None if decode_settings.raw_get::<bool>("null")? => Value::Nil,
                None => Value::Function(null_sentinel.clone()),
            };
            let extended = decode_settings
                .raw_get::<LuaString>("decoder_preset")?
                .as_bytes()
                .as_ref()
                == b"extended";
            crate::watchdog::work("json.decode", || {
                decode(
                    lua,
                    input,
                    position,
                    null,
                    (args.get(1), args.get(2)),
                    (&object_meta, &array_meta),
                    extended,
                )
            })
        },
    )?;
    json.raw_set(
        "decode",
        decode::with_plain_path(lua, general, plain_decode, (&metas.0, &metas.1))?,
    )?;
    encode::register(lua, &json, settings, return_null, encode_flags)?;
    for (name, value) in [
        ("_NAME", "lua-rapidjson"),
        ("_VERSION", "lua-rapidjson 1.2.0"),
        ("version", "lua-rapidjson 1.2.0"),
        (
            "_COPYRIGHT",
            "Copyright (C) 2015 Xpol Wan; 2020, Gottfried Leibniz",
        ),
        ("_DESCRIPTION", "rapidjson bindings for Lua"),
    ] {
        json.raw_set(name, value)?;
    }
    json.raw_set("_COMPAT", false)?;
    json.raw_set("using_lpeg", false)?;
    json.raw_set(
        "use_lpeg",
        lua.create_function(|lua, _: Variadic<Value>| -> Result<()> {
            Err(Error::runtime(format!(
                "{}use_lpeg has been deprecated!",
                location(lua, 1)
            )))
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
    table.set_metatable(meta.cloned())
}

fn has_type(table: &Table, name: &str) -> Result<bool> {
    let Some(meta) = table.metatable() else {
        return Ok(false);
    };
    Ok(
        matches!(meta.raw_get::<Value>("__jsontype")?, Value::String(tag) if tag.as_bytes().as_ref() == name.as_bytes()),
    )
}
