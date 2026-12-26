use super::{Vector, arithmetic, location, matrix::matrix, type_name, vector};
use mlua::{Error, IntoLua, Lua, MultiValue, Result, Value};

pub(super) fn scalar(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Integer(value) => Some(*value as f64),
        Value::Number(value) => Some(*value),
        _ => None,
    }
}

pub(super) fn argument_error(
    name: &str,
    position: usize,
    expected: &str,
    args: &MultiValue,
) -> Error {
    let kind = args.get(position - 1).map_or("no value", type_name);
    Error::runtime(format!(
        "bad argument #{position} to '{name}' ({expected} expected, got {kind})"
    ))
}

pub(super) fn dot(left: Vector, right: Vector) -> f32 {
    let [x, y, z, w] = std::array::from_fn(|i| left.components[i] * right.components[i]);
    match left.dimensions() {
        2 => x + y,
        3 => (x + y) + z,
        _ => (x + y) + (z + w),
    }
}

pub(super) fn normalized(mut v: Vector) -> Vector {
    let squared = dot(v, v);
    if v.tag == 23 && squared == 0.0 {
        v.components = [0.0, 0.0, 0.0, 1.0];
        return v;
    }
    let factor = reciprocal_length(v.tag, squared);
    let n = v.dimensions();
    for x in &mut v.components[..n] {
        *x *= factor;
    }
    v
}

fn reciprocal_length(tag: i8, squared: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if tag == 22 {
        use std::arch::x86_64::{_mm_cvtss_f32, _mm_rsqrt_ss, _mm_set_ss};
        return unsafe { _mm_cvtss_f32(_mm_rsqrt_ss(_mm_set_ss(squared))) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = tag;
    squared.sqrt().recip()
}

fn slerp(mut left: Vector, mut right: Vector, fraction: f32) -> Vector {
    let mut cosine = dot(left, right);
    if left.tag == 23 && cosine < 0.0 {
        cosine = -cosine;
        right.components = right.components.map(|x| -x);
    }
    let (a, b, divisor) = if cosine > 1.0 - f32::EPSILON {
        (1.0 - fraction, fraction, 1.0)
    } else {
        let angle = cosine.acos();
        let denominator = angle.sin();
        let a = ((1.0 - fraction) * angle).sin();
        let b = (fraction * angle).sin();
        if left.tag == 23 {
            (a, b, denominator)
        } else {
            (a / denominator, b / denominator, 1.0)
        }
    };
    for i in 0..left.dimensions() {
        left.components[i] = (left.components[i] * a + right.components[i] * b) / divisor;
    }
    left
}

fn clamp(value: &Value, low: &Value, high: &Value) -> Option<ClampResult> {
    Some(match (value, low, high) {
        (Value::Integer(value), Value::Integer(low), Value::Integer(high)) => {
            ClampResult::Number(*value.max(low).min(high) as f64)
        }
        (Value::Number(value), Value::Number(low), Value::Number(high)) => {
            ClampResult::Number(value.max(*low).min(*high))
        }
        _ => {
            let (mut value, low, high) = (vector(value)?, vector(low)?, vector(high)?);
            if value.tag == 23 || value.tag != low.tag || value.tag != high.tag {
                return None;
            }
            for (index, component) in value.components.iter_mut().enumerate() {
                *component = component
                    .max(low.components[index])
                    .min(high.components[index]);
            }
            ClampResult::Vector(value)
        }
    })
}

enum ClampResult {
    Number(f64),
    Vector(Vector),
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    globals.raw_get::<mlua::Table>("math")?.raw_set(
        "clamp",
        lua.create_function(|lua, (value, low, high): (Value, Value, Value)| {
            match clamp(&value, &low, &high) {
                Some(ClampResult::Number(value)) => Ok(Value::Number(value)),
                Some(ClampResult::Vector(value)) => value.into_lua(lua),
                None => Err(Error::runtime(format!(
                    "{}number or vector expected",
                    location(lua, 1)
                ))),
            }
        })?,
    )?;
    globals.raw_set(
        "dot",
        lua.create_function(|_, args: MultiValue| {
            if let (Some(Value::Integer(a)), Some(Value::Integer(b))) = (args.front(), args.get(1))
            {
                return Ok(Value::Integer(a.wrapping_mul(*b)));
            }
            if let (Some(a), Some(b)) = (scalar(args.front()), scalar(args.get(1))) {
                return Ok(Value::Number(a * b));
            }
            if let (Some(a), Some(b)) =
                (args.front().and_then(vector), args.get(1).and_then(vector))
                && a.tag == b.tag
            {
                return Ok(Value::Number(f64::from(dot(a, b))));
            }
            Err(argument_error("dot", 1, "number or vector type", &args))
        })?,
    )?;
    globals.raw_set(
        "cross",
        lua.create_function(|lua, args: MultiValue| {
            let a = args
                .front()
                .and_then(vector)
                .filter(|v| matches!(v.tag, 20 | 21 | 23))
                .ok_or_else(|| argument_error("cross", 1, "vector2, vector3, or quat", &args))?;
            let expected = if a.tag == 20 {
                "vector2"
            } else {
                "vector3 or quat"
            };
            let b = args
                .get(1)
                .and_then(vector)
                .ok_or_else(|| argument_error("cross", 2, expected, &args))?;
            let result = match (a.tag, b.tag) {
                (20, 20) => {
                    return Ok(Value::Number(f64::from(
                        a.components[0] * b.components[1] - a.components[1] * b.components[0],
                    )));
                }
                (21, 21) => {
                    let [x, y, z, _] = a.components;
                    let [i, j, k, _] = b.components;
                    Vector::xyz(arithmetic::cross_product([x, y, z], [i, j, k]))
                }
                (23, 23) => arithmetic::hamilton_product(a, b),
                (23, 21) => arithmetic::rotate(a, b),
                (21, 23) => arithmetic::rotate(arithmetic::inverse(b), a),
                _ => return Err(argument_error("cross", 2, expected, &args)),
            };
            result.into_lua(lua)
        })?,
    )?;
    globals.raw_set(
        "inv",
        lua.create_function(|lua, args: MultiValue| {
            if let Some(inverse) = args
                .front()
                .and_then(matrix)
                .and_then(|matrix| matrix.inverse())
            {
                return inverse.into_lua(lua);
            }
            args.front()
                .and_then(vector)
                .filter(|v| v.tag == 23)
                .map(|v| arithmetic::inverse(v).into_lua(lua))
                .transpose()?
                .ok_or_else(|| argument_error("inv", 1, "quat or symmetric matrix", &args))
        })?,
    )?;
    globals.raw_set(
        "norm",
        lua.create_function(|_, args: MultiValue| {
            args.front()
                .and_then(vector)
                .map(normalized)
                .ok_or_else(|| argument_error("norm", 1, "vector or quat", &args))
        })?,
    )?;
    globals.raw_set(
        "slerp",
        lua.create_function(|_, args: MultiValue| {
            match (
                args.front().and_then(vector),
                args.get(1).and_then(vector),
                scalar(args.get(2)),
            ) {
                (Some(a), Some(b), Some(t)) if a.tag == b.tag => Ok(slerp(a, b, t as f32)),
                _ => Err(Error::runtime("slerp(v, v, a) or slerp(q, q, a) expected")),
            }
        })?,
    )
}

#[cfg(test)]
mod tests {
    use mlua::{Lua, Result};

    #[test]
    fn reports_stock_vector_math_argument_errors() -> Result<()> {
        let lua = Lua::new();
        super::super::register(&lua)?;
        for (call, expected) in [
            (
                "dot()",
                "bad argument #1 to 'dot' (number or vector type expected, got no value)",
            ),
            (
                "dot(vec2(1,2), vec3(1,2,3))",
                "bad argument #1 to 'dot' (number or vector type expected, got vector)",
            ),
            (
                "cross(vec2(1,2), 1)",
                "bad argument #2 to 'cross' (vector2 expected, got number)",
            ),
            (
                "cross(quat(1,2,3,4), 1)",
                "bad argument #2 to 'cross' (vector3 or quat expected, got number)",
            ),
            (
                "norm('1')",
                "bad argument #1 to 'norm' (vector or quat expected, got string)",
            ),
            (
                "inv(1)",
                "bad argument #1 to 'inv' (quat or symmetric matrix expected, got number)",
            ),
            (
                "slerp(vec3(3,3,3), vec3(4,4,4), '1')",
                "slerp(v, v, a) or slerp(q, q, a) expected",
            ),
        ] {
            let error = lua.load(call).exec().unwrap_err().to_string();
            assert!(error.contains(expected), "{call}: {error}");
        }
        Ok(())
    }
}
