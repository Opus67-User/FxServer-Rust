use std::collections::BTreeSet;

use mlua::{Function, Lua, LuaString, Table, Value};

use super::super::arguments::scalar_argument;
use super::ENTITIES_IN_RADIUS;
use crate::server::ScriptWorld;

type RadiusArguments = (Value, Value, Value, Value, Value, Value);

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<Function> {
    let slot = scalar_argument(lua, ENTITIES_IN_RADIUS)?;
    let named_slot = slot.clone();
    let read = world.clone();
    globals.raw_set(
        "GetEntitiesInRadius",
        lua.create_function(
            move |lua,
                  (x, y, z, radius, kind, sort, models): (
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
            )| {
                let models = radius_models_from_table(models)?;
                let handles = radius_query(
                    read.as_ref(),
                    &named_slot,
                    (x, y, z, radius, kind, sort),
                    &models,
                )?;
                lua.create_sequence_from(handles)
            },
        )?,
    )?;

    let read = world.clone();
    lua.create_function(
        move |lua,
              (x, y, z, radius, kind, sort, bytes, length): (
            Value,
            Value,
            Value,
            Value,
            Value,
            Value,
            Option<LuaString>,
            Value,
        )| {
            let length = slot.call::<i32>(length)? as u32 as usize;
            let models = bytes.as_ref().and_then(|bytes| {
                let bytes = bytes.as_bytes();
                let data = bytes.get(..length)?;
                let size = match data {
                    [tag @ 0x90..=0x9f, ..] => (tag & 0x0f) as usize,
                    [0xdc, hi, lo, ..] => u16::from_be_bytes([*hi, *lo]) as usize,
                    [0xdd, a, b, c, d, ..] => u32::from_be_bytes([*a, *b, *c, *d]) as usize,
                    _ => return None,
                };
                if size >= data.len() {
                    return None;
                }
                rmp_serde::from_slice::<Vec<i32>>(data).ok()
            });
            let models = models.unwrap_or_default().into_iter().collect();
            let handles =
                radius_query(read.as_ref(), &slot, (x, y, z, radius, kind, sort), &models)?;
            lua.create_sequence_from(handles)
        },
    )
}

fn radius_models_from_table(value: Value) -> mlua::Result<BTreeSet<i32>> {
    let Value::Table(models) = value else {
        return Ok(BTreeSet::new());
    };
    let length = models.raw_len();
    let mut hashes = BTreeSet::new();
    let mut count = 0;
    for pair in models.pairs::<Value, Value>() {
        let (Value::Integer(index), Value::Integer(model)) = pair? else {
            return Ok(BTreeSet::new());
        };
        let Ok(model) = i32::try_from(model) else {
            return Ok(BTreeSet::new());
        };
        if !(1..=length).contains(&(index as usize)) {
            return Ok(BTreeSet::new());
        }
        hashes.insert(model);
        count += 1;
    }
    Ok(if count == length {
        hashes
    } else {
        BTreeSet::new()
    })
}

fn radius_query(
    world: Option<&ScriptWorld>,
    convert: &Function,
    (x, y, z, radius, kind, sort): RadiusArguments,
    models: &BTreeSet<i32>,
) -> mlua::Result<Vec<i32>> {
    let float = |value| {
        convert
            .call::<i32>(value)
            .map(|bits| f32::from_bits(bits as u32))
    };
    let origin = [float(x)?, float(y)?, float(z)?];
    let radius = float(radius)?;
    let kind = convert.call::<i32>(kind)?;
    let sort = convert.call::<i32>(sort)? as u8 != 0;
    Ok(world.map_or_else(Vec::new, |world| {
        world.entities_in_radius(origin, radius, kind, sort, models)
    }))
}
