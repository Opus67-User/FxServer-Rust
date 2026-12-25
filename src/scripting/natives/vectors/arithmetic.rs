use super::{Vector, location, vector};
use mlua::{Error, Function, IntoLua, Lua, MetaMethod, UserDataFields, UserDataMethods, Value};

const QUATERNION: i8 = 23;

pub(super) fn binary<F: UserDataFields<Vector>>(fields: &mut F) {
    for operation in [
        MetaMethod::Add,
        MetaMethod::Sub,
        MetaMethod::Mul,
        MetaMethod::Div,
        MetaMethod::Pow,
        MetaMethod::Mod,
        MetaMethod::IDiv,
        MetaMethod::BAnd,
        MetaMethod::BOr,
        MetaMethod::BXor,
        MetaMethod::Shl,
        MetaMethod::Shr,
        MetaMethod::Concat,
    ] {
        fields.add_meta_field_with(operation, move |lua| {
            let dispatch = lua.create_function(move |lua, (left, right): (Value, Value)| {
                let handler = super::metafield(&right, operation.name())?;
                if !handler.is_nil() {
                    return Ok((true, handler));
                }
                if operation == MetaMethod::Concat {
                    return concat(lua, left, right).map(|result| (false, result));
                }
                match evaluate(operation, &left, &right) {
                    Some(result) => Ok((false, result.into_lua(lua)?)),
                    None => Err(operand_error(lua, operation, left, right)?),
                }
            })?;
            lua.load(
                r#"
                local dispatch = ...
                return function(left, right)
                    local custom, result = dispatch(left, right)
                    if custom then return result(left, right) end
                    return result
                end
            "#,
            )
            .set_name("Vector operation")
            .call::<Function>(dispatch)
        });
    }
}

fn operand_error(
    lua: &Lua,
    operation: MetaMethod,
    left: Value,
    right: Value,
) -> mlua::Result<Error> {
    let bitwise = is_bitwise(operation);
    let string_left = left.is_string();
    let message = if !bitwise && (string_left || right.is_string()) {
        let other = if string_left && lua.coerce_number(left)?.is_none() {
            "vector"
        } else {
            "string"
        };
        let name = operation.name().trim_start_matches('_');
        format!("attempt to {name} a 'string' with a '{other}'")
    } else {
        let vector_left = vector(&left).is_some();
        let kind = match (bitwise, vector_left) {
            (true, _) => "bitwise operation",
            (false, true) => "unsupported operation",
            (false, false) => "arithmetic",
        };
        let operand = if vector_left || number(&left).is_some() {
            "vector"
        } else {
            left.type_name()
        };
        format!("attempt to perform {kind} on a {operand} value")
    };
    let level = if string_left && !bitwise { 3 } else { 2 };
    Ok(Error::runtime(format!("{}{message}", location(lua, level))))
}

fn concat(lua: &Lua, left: Value, right: Value) -> mlua::Result<Value> {
    if let (Some(mut v), Value::Boolean(flag)) = (vector(&left), &right)
        && v.dimensions() < 4
    {
        v.components[v.dimensions()] = f32::from(*flag);
        v.tag += 1;
        return v.into_lua(lua);
    }
    let string = |value: Value| {
        if vector(&value).is_some() {
            return lua.create_string(value.to_string()?);
        }
        let kind = value.type_name();
        lua.coerce_string(value)?
            .ok_or_else(|| Error::runtime(format!("attempt to concatenate a {kind} value")))
    };
    let a = string(left)?;
    let b = string(right)?;
    lua.create_string([a.as_bytes().as_ref(), b.as_bytes().as_ref()].concat())
        .map(Value::String)
}

pub(super) fn register<M: UserDataMethods<Vector>>(methods: &mut M) {
    methods.add_meta_method(MetaMethod::BNot, |lua, _, ()| -> mlua::Result<()> {
        Err(Error::runtime(format!(
            "{}attempt to perform bitwise operation on a vector value",
            location(lua, 1)
        )))
    });
}

fn evaluate(operation: MetaMethod, left: &Value, right: &Value) -> Option<Vector> {
    match (vector(left), vector(right)) {
        (Some(left), Some(right)) => combine(operation, left, right),
        (Some(left), None) => {
            if is_bitwise(operation) && left.tag != QUATERNION {
                let Value::Integer(right) = right else {
                    return None;
                };
                Some(map_components(left, |component, _| {
                    bitwise(operation, component_to_integer(component), *right) as f32
                }))
            } else {
                scalar_right(operation, left, number(right)?)
            }
        }
        (None, Some(right)) => scalar_left(operation, number(left)?, right),
        (None, None) => None,
    }
}

fn number(value: &Value) -> Option<f32> {
    match value {
        Value::Integer(value) => Some(*value as f32),
        Value::Number(value) => Some(*value as f32),
        _ => None,
    }
}

fn map_components(mut vector: Vector, apply: impl Fn(f32, usize) -> f32) -> Vector {
    for index in 0..vector.dimensions() {
        vector.components[index] = apply(vector.components[index], index);
    }
    vector
}

fn combine(operation: MetaMethod, left: Vector, right: Vector) -> Option<Vector> {
    match (operation, left.tag, right.tag) {
        (MetaMethod::Mul, QUATERNION, QUATERNION) => Some(hamilton_product(left, right)),
        (MetaMethod::Mul, QUATERNION, 21 | 22) => Some(rotate(left, right)),
        (MetaMethod::Mul, 21 | 22, QUATERNION) => Some(rotate(inverse(right), left)),
        (_, left_tag, right_tag)
            if left_tag == right_tag
                && (left_tag != QUATERNION
                    || matches!(operation, MetaMethod::Add | MetaMethod::Sub)) =>
        {
            Some(map_components(left, |value, index| {
                componentwise(operation, value, right.components[index])
            }))
        }
        _ => None,
    }
}

fn scalar_right(operation: MetaMethod, vector: Vector, scalar: f32) -> Option<Vector> {
    if vector.tag == QUATERNION {
        return match operation {
            MetaMethod::Mul | MetaMethod::Div => Some(map_components(vector, |value, _| {
                componentwise(operation, value, scalar)
            })),
            MetaMethod::Pow => Some(quaternion_power(vector, scalar)),
            _ => None,
        };
    }
    Some(map_components(vector, |value, _| {
        componentwise(operation, value, scalar)
    }))
}

fn scalar_left(operation: MetaMethod, scalar: f32, vector: Vector) -> Option<Vector> {
    match operation {
        MetaMethod::Div if vector.tag == QUATERNION => {
            Some(map_components(inverse(vector), |value, _| scalar * value))
        }
        MetaMethod::Add | MetaMethod::Sub | MetaMethod::Mul | MetaMethod::Div => {
            Some(map_components(vector, |value, _| {
                componentwise(operation, scalar, value)
            }))
        }
        _ => None,
    }
}

fn componentwise(operation: MetaMethod, left: f32, right: f32) -> f32 {
    match operation {
        MetaMethod::Add => left + right,
        MetaMethod::Sub => left - right,
        MetaMethod::Mul => left * right,
        MetaMethod::Div => left / right,
        MetaMethod::Pow => left.powf(right),
        MetaMethod::Mod => left % right,
        MetaMethod::IDiv => (left / right).floor(),
        _ => bitwise(
            operation,
            component_to_integer(left),
            component_to_integer(right),
        ) as f32,
    }
}

fn component_to_integer(value: f32) -> i64 {
    if value >= i64::MIN as f32 && value < -(i64::MIN as f32) {
        value as i64
    } else {
        i64::MIN
    }
}

fn is_bitwise(operation: MetaMethod) -> bool {
    matches!(
        operation,
        MetaMethod::BAnd | MetaMethod::BOr | MetaMethod::BXor | MetaMethod::Shl | MetaMethod::Shr
    )
}

fn bitwise(operation: MetaMethod, left: i64, right: i64) -> i64 {
    match operation {
        MetaMethod::BAnd => left & right,
        MetaMethod::BOr => left | right,
        MetaMethod::BXor => left ^ right,
        MetaMethod::Shl => left.wrapping_shl(right as u32),
        MetaMethod::Shr => left.wrapping_shr(right as u32),
        _ => unreachable!(),
    }
}

pub(super) fn hamilton_product(left: Vector, right: Vector) -> Vector {
    let [x, y, z, w] = left.components;
    let [a, b, c, d] = right.components;
    Vector {
        tag: QUATERNION,
        components: [
            w * a + x * d + y * c - z * b,
            w * b + y * d + z * a - x * c,
            w * c + z * d + x * b - y * a,
            w * d - x * a - y * b - z * c,
        ],
    }
}

pub(super) fn inverse(mut quaternion: Vector) -> Vector {
    let [x, y, z, w] = quaternion.components;
    let norm_squared = (x * x + y * y) + (z * z + w * w);
    quaternion.components = [
        x / -norm_squared,
        y / -norm_squared,
        z / -norm_squared,
        w / norm_squared,
    ];
    quaternion
}

pub(super) fn rotate(quaternion: Vector, mut vector: Vector) -> Vector {
    let [x, y, z, w] = quaternion.components;
    let [a, b, c, _] = vector.components;
    let axis = [x, y, z];
    let cross = cross_product(axis, [a, b, c]);
    let second_cross = cross_product(axis, cross);
    for index in 0..3 {
        vector.components[index] += 2.0 * (w * cross[index] + second_cross[index]);
    }
    vector
}

pub(super) fn cross_product([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn quaternion_power(mut quaternion: Vector, exponent: f32) -> Vector {
    let [x, y, z, w] = quaternion.components;
    quaternion.components = if exponent.abs() < f32::EPSILON {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        let imaginary_squared = x * x + y * y + z * z;
        let magnitude = (imaginary_squared + w * w).sqrt();
        let cosine = w / magnitude;
        if cosine.abs() > 0.5_f32.cos() && imaginary_squared < f32::MIN_POSITIVE {
            [0.0, 0.0, 0.0, w.powf(exponent)]
        } else {
            let angle = if cosine.abs() > 0.5_f32.cos() {
                (imaginary_squared.sqrt() / magnitude).asin()
            } else {
                cosine.acos()
            };
            let scaled_angle = angle * exponent;
            let imaginary_scale = scaled_angle.sin() / angle.sin();
            let magnitude_scale = magnitude.powf(exponent - 1.0);
            [
                x * imaginary_scale * magnitude_scale,
                y * imaginary_scale * magnitude_scale,
                z * imaginary_scale * magnitude_scale,
                scaled_angle.cos() * magnitude * magnitude_scale,
            ]
        }
    };
    quaternion
}

#[cfg(test)]
mod tests {
    use mlua::{Lua, Value};

    #[test]
    fn rejects_unsupported_arithmetic_operand_orders_and_types() {
        let lua = Lua::new();
        super::super::register(&lua).unwrap();
        for (expression, message) in [
            (
                "vector2(1, 2) + vector3(1, 2, 3)",
                "perform unsupported operation on a vector value",
            ),
            ("vector2(1, 2) + '2'", "add a 'string' with a 'string'"),
            ("'2' * vector2(1, 2)", "mul a 'string' with a 'string'"),
            ("'a' // vector2(1, 2)", "idiv a 'string' with a 'vector'"),
            (
                "vector3(1, 2, 3) + nil",
                "perform unsupported operation on a vector value",
            ),
            (
                "nil + vector3(1, 2, 3)",
                "perform arithmetic on a nil value",
            ),
            (
                "true - vector3(1, 2, 3)",
                "perform arithmetic on a boolean value",
            ),
            (
                "{} / quat(1, 2, 3, 4)",
                "perform arithmetic on a table value",
            ),
            ("2 ^ vector2(1, 2)", "perform arithmetic on a vector value"),
            ("2 % vector2(1, 2)", "perform arithmetic on a vector value"),
            ("2 // vector2(1, 2)", "perform arithmetic on a vector value"),
            (
                "quat(1, 2, 3, 4) + 2",
                "perform unsupported operation on a vector value",
            ),
            (
                "quat(1, 2, 3, 4) - 2",
                "perform unsupported operation on a vector value",
            ),
            (
                "quat(1, 2, 3, 4) / quat(1, 2, 3, 4)",
                "perform unsupported operation on a vector value",
            ),
            (
                "quat(1, 2, 3, 4) * vector2(1, 2)",
                "perform unsupported operation on a vector value",
            ),
            (
                "quat(1, 2, 3, 4) + vector4(1, 2, 3, 4)",
                "perform unsupported operation on a vector value",
            ),
            (
                "2 & vector2(1, 2)",
                "perform bitwise operation on a vector value",
            ),
            (
                "nil & vector2(1, 2)",
                "perform bitwise operation on a nil value",
            ),
            (
                "vector2(1, 2) & 2.0",
                "perform bitwise operation on a vector value",
            ),
            (
                "quat(1, 2, 3, 4) & 2",
                "perform bitwise operation on a vector value",
            ),
            (
                "~vector2(1, 2)",
                "perform bitwise operation on a vector value",
            ),
        ] {
            let error = lua
                .load(format!("local result = {expression} return result"))
                .set_name("=probe")
                .eval::<Value>()
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!("probe:1: attempt to {message}")),
                "{expression}: {error}"
            );
        }
    }
}
