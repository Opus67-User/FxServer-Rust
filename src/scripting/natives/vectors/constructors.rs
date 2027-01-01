use super::{Vector, arithmetic, location, math, vector};
use crate::scripting::native_functions::{general, with_fast_path};
use mlua::{Error, IntoLua, Lua, MultiValue, Result, Value, ffi};
use std::{ffi::c_int, rc::Rc};

#[derive(Clone, Copy)]
enum Kind {
    Float,
    Integer,
    Boolean,
}

impl Kind {
    fn cast(self, value: &Value) -> Option<f64> {
        match value {
            Value::Boolean(value) => Some(f64::from(*value)),
            Value::Integer(value) => Some(match self {
                Self::Float => *value as f32 as f64,
                Self::Integer => *value as i32 as f64,
                Self::Boolean => f64::from(*value != 0),
            }),
            Value::Number(value) => Some(match self {
                Self::Float => *value as f32 as f64,
                Self::Integer => {
                    if (-2147483648.0..2147483648.0).contains(value) {
                        *value as i32 as f64
                    } else {
                        i32::MIN as f64
                    }
                }
                Self::Boolean => f64::from(*value != 0.0),
            }),
            _ => None,
        }
    }

    fn scalar(self, value: f64) -> Value {
        match self {
            Self::Float => Value::Number(value),
            Self::Integer => Value::Integer(value as i64),
            Self::Boolean => Value::Boolean(value != 0.0),
        }
    }
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    for (prefix, kind) in [
        ("vec", Kind::Float),
        ("ivec", Kind::Integer),
        ("bvec", Kind::Boolean),
    ] {
        for size in 0..=4 {
            let suffix = if size == 0 {
                String::new()
            } else {
                size.to_string()
            };
            let name = format!("{prefix}{suffix}");
            let key = name.clone();
            let mut constructor = lua.create_function(move |lua, args: MultiValue| {
                construct(lua, &name, kind, size, args)
            })?;
            if matches!(kind, Kind::Float) && size >= 2 {
                constructor = with_fast_path(lua, &constructor, &Rc::new(size), from_numbers)?;
            }
            globals.raw_set(key, &constructor)?;
            if matches!(kind, Kind::Float) {
                globals.raw_set(format!("vector{suffix}"), constructor)?;
            }
        }
    }
    let quat = lua.create_function(quaternion)?;
    globals.raw_set("qua", &quat)?;
    globals.raw_set("quat", quat)
}

unsafe extern "C-unwind" fn from_numbers(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let size = *ffi::lua_touserdata(state, ffi::lua_upvalueindex(2)).cast::<usize>();
        let mut components = [0.0; 4];
        if ffi::lua_gettop(state) as usize != size {
            return general(state);
        }
        for (index, component) in (1..).zip(&mut components[..size]) {
            *component = match ffi::lua_type(state, index) {
                ffi::LUA_TNUMBER if ffi::lua_isinteger(state, index) != 0 => {
                    ffi::lua_tointeger(state, index) as f32
                }
                ffi::LUA_TNUMBER => ffi::lua_tonumber(state, index) as f32,
                _ => return general(state),
            };
        }
        let vector = Vector {
            tag: 18 + size as i8,
            components,
        };
        vector.push(state);
        1
    }
}

fn construct(lua: &Lua, name: &str, kind: Kind, size: usize, args: MultiValue) -> Result<Value> {
    let mut components = [0.0; 4];
    let capacity = if size == 0 { 4 } else { size };
    let mut len = 0;
    for (i, arg) in args.iter().enumerate() {
        let invalid = |reason| {
            let called = lua
                .inspect_stack(0, |frame| frame.names().name.map(|name| name.into_owned()))
                .flatten();
            Error::runtime(format!(
                "{}bad argument #{} to '{}' (invalid vector {reason})",
                location(lua, 1),
                i + 1,
                called.as_deref().unwrap_or(name)
            ))
        };
        if len == capacity {
            return Err(invalid("dimensions"));
        }
        if let Some(value) = kind.cast(arg) {
            if args.len() == 1 && size > 0 {
                components[..size].fill(value);
                len = size;
            } else {
                components[len] = value;
                len += 1;
            }
        } else if let Some(v) = vector(arg) {
            if v.tag == 23 && capacity - len < 4 {
                return Err(invalid("dimensions"));
            }
            for value in v.components().take(capacity - len) {
                components[len] = kind.cast(&Value::Number(f64::from(value))).unwrap();
                len += 1;
            }
        } else if let Value::Table(table) = arg {
            for j in 1..=table.raw_len().min(capacity - len) {
                components[len] = kind
                    .cast(&table.raw_get(j)?)
                    .ok_or_else(|| invalid("type"))?;
                len += 1;
            }
        } else {
            return Err(invalid("type"));
        }
    }
    if size != 0 && len != size {
        return Err(Error::runtime(format!(
            "{}vector{size} requires 1 or {size} values",
            location(lua, 1)
        )));
    }
    match len {
        0 => Err(Error::runtime(format!(
            "{}vector requires 1 to 4 values",
            location(lua, 1)
        ))),
        1 if size == 1 && args.len() == 1 && kind.cast(&args[0]).is_some() => {
            Ok(Value::Number(components[0] as f32 as f64))
        }
        1 => Ok(kind.scalar(components[0])),
        _ => Vector {
            tag: 18 + len as i8,
            components: components.map(|v| v as f32),
        }
        .into_lua(lua),
    }
}

fn quaternion(lua: &Lua, args: MultiValue) -> Result<Value> {
    let second = args.get(1);
    let direction = second.and_then(vector).filter(|v| v.tag == 21);
    let components = if args.is_empty() {
        [0.0, 0.0, 0.0, 1.0]
    } else if let Some(w) = math::scalar(args.front()) {
        if let Some(axis) = direction {
            let (s, c) = (w.to_radians() as f32 * 0.5).sin_cos();
            let [x, y, z, _] = axis.components;
            [x * s, y * s, z * s, c]
        } else if let Some(x) = math::scalar(second) {
            let component = |i| -> Result<f32> {
                lua.coerce_number(args.get(i - 1).cloned().unwrap_or_default())?
                    .map(|n| n as f32)
                    .ok_or_else(|| math::argument_error("quat", i, "number", &args))
            };
            let z = component(4)?;
            [x as f32, component(3)?, z, w as f32]
        } else {
            return Err(Error::runtime("{w, x, y, z} or {angle, axis} expected"));
        }
    } else if let Some(v) = args
        .front()
        .and_then(vector)
        .filter(|v| matches!(v.tag, 21 | 23))
    {
        if v.tag == 23 {
            return Ok(args[0].clone());
        }
        let [x, y, z, _] = v.components;
        if second.is_none() {
            let [(sx, cx), (sy, cy), (sz, cz)] = [x, y, z].map(|r| (r * 0.5).sin_cos());
            [
                sx * cy * cz - cx * sy * sz,
                cx * sy * cz + sx * cy * sz,
                cx * cy * sz - sx * sy * cz,
                cx * cy * cz + sx * sy * sz,
            ]
        } else if let Some(w) = math::scalar(second) {
            [x, y, z, w as f32]
        } else if let Some(to) = direction {
            rotation_between(v, to)
        } else {
            return Err(Error::runtime("{euler}, {from, to}, or {xyz, w} expected"));
        }
    } else if let Some(matrix) = args.front().and_then(super::matrix::matrix) {
        return matrix
            .quaternion()
            .ok_or_else(|| super::matrix::quaternion_error(lua, &args))?
            .into_lua(lua);
    } else {
        return Err(math::argument_error(
            "quat",
            1,
            "number, vector3, or matrix",
            &args,
        ));
    };
    Vector {
        tag: 23,
        components,
    }
    .into_lua(lua)
}

fn rotation_between(from: Vector, to: Vector) -> [f32; 4] {
    let magnitude = (math::dot(from, from) * math::dot(to, to)).sqrt();
    let w = magnitude + math::dot(from, to);
    let [x, y, z, _] = from.components;
    let components = if w < 1e-6 * magnitude {
        if x.abs() > z.abs() {
            [-y, x, 0.0, 0.0]
        } else {
            [0.0, -z, y, 0.0]
        }
    } else {
        let [a, b, c, _] = to.components;
        let [i, j, k] = arithmetic::cross_product([x, y, z], [a, b, c]);
        [i, j, k, w]
    };
    math::normalized(Vector {
        tag: 23,
        components,
    })
    .components
}
