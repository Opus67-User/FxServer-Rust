use mlua::{AnyUserData, Function, Lua, MetaMethod, MultiValue, UserData, UserDataMethods, Value};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::scripting) struct Vector {
    tag: i8,
    components: [f32; 4],
}

impl Vector {
    pub(super) fn xyz([x, y, z]: [f32; 3]) -> Self {
        Self {
            tag: 21,
            components: [x, y, z, 0.0],
        }
    }

    fn dimensions(self) -> usize {
        match self.tag {
            20 => 2,
            21 => 3,
            _ => 4,
        }
    }

    fn name(self) -> &'static str {
        match self.tag {
            20 => "vector2",
            21 => "vector3",
            22 => "vector4",
            _ => "quat",
        }
    }

    pub(in crate::scripting) fn components(self) -> impl Iterator<Item = f32> {
        self.components.into_iter().take(self.dimensions())
    }

    pub(in crate::scripting) fn tag(self) -> i8 {
        self.tag
    }

    pub(in crate::scripting) fn bytes(self) -> Vec<u8> {
        self.components[..self.dimensions()]
            .iter()
            .flat_map(|component| component.to_le_bytes())
            .collect()
    }

    pub(in crate::scripting) fn from_bytes(tag: i8, bytes: &[u8]) -> Option<Self> {
        let mut vector = Self {
            tag,
            components: [0.0; 4],
        };
        if bytes.len() != vector.dimensions() * 4 {
            return None;
        }
        for (component, bytes) in vector.components.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *component = f32::from_le_bytes(*bytes);
        }
        Some(vector)
    }
}

impl UserData for Vector {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |_, value, key: Value| {
            let index = match key {
                Value::Integer(index @ 1..=4) => (index - 1) as usize,
                Value::String(key) => match &*key.as_bytes() {
                    b"x" => 0,
                    b"y" => 1,
                    b"z" => 2,
                    b"w" => 3,
                    _ => return Ok(Value::Nil),
                },
                _ => return Ok(Value::Nil),
            };
            Ok(if index < value.dimensions() {
                Value::Number(f64::from(value.components[index]))
            } else {
                Value::Nil
            })
        });
        methods.add_meta_method(MetaMethod::Eq, |_, left, right: AnyUserData| {
            Ok(right.borrow::<Vector>().is_ok_and(|right| *left == *right))
        });
        methods.add_meta_method(MetaMethod::Len, |_, value, ()| {
            Ok(value.components[..value.dimensions()]
                .iter()
                .map(|component| component * component)
                .sum::<f32>()
                .sqrt())
        });
        methods.add_meta_method(MetaMethod::Unm, |_, value, ()| {
            let mut result = *value;
            result.components = result.components.map(|component| -component);
            Ok(result)
        });
        methods.add_meta_method(MetaMethod::ToString, |_, value, ()| {
            let parts = value.components[..value.dimensions()]
                .iter()
                .map(|component| format!("{component:.6}"))
                .collect::<Vec<_>>()
                .join(", ");
            Ok(format!("{}({parts})", value.name()))
        });
        for (operation, apply) in [
            (
                MetaMethod::Add,
                (|left, right| left + right) as fn(f32, f32) -> f32,
            ),
            (MetaMethod::Sub, |left, right| left - right),
            (MetaMethod::Mul, |left, right| left * right),
            (MetaMethod::Div, |left, right| left / right),
        ] {
            methods.add_meta_function(operation, move |_, (left, right): (Value, Value)| {
                let left_vector = vector(&left);
                let right_vector = vector(&right);
                let mut result = left_vector
                    .or(right_vector)
                    .ok_or_else(|| mlua::Error::runtime("vector operand expected"))?;
                let lhs = operands(&left, left_vector, result.tag)?;
                let rhs = operands(&right, right_vector, result.tag)?;
                for index in 0..result.dimensions() {
                    result.components[index] = apply(lhs[index], rhs[index]);
                }
                Ok(result)
            });
        }
    }
}

fn vector(value: &Value) -> Option<Vector> {
    if let Value::UserData(data) = value {
        return data.borrow::<Vector>().ok().map(|value| *value);
    }
    None
}

fn operands(value: &Value, vector: Option<Vector>, tag: i8) -> mlua::Result<[f32; 4]> {
    match (value, vector) {
        (_, Some(vector)) if vector.tag == tag => Ok(vector.components),
        (Value::Number(value), _) => Ok([*value as f32; 4]),
        (Value::Integer(value), _) => Ok([*value as f32; 4]),
        _ => Err(mlua::Error::runtime("incompatible vector operand")),
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    let original_type: Function = globals.raw_get("type")?;
    globals.raw_set(
        "type",
        lua.create_function(move |lua, value: Value| {
            if let Some(vector) = vector(&value) {
                return lua.create_string(vector.name());
            }
            original_type.call(value)
        })?,
    )?;
    for (name, alias, tag, count) in [
        ("vector2", "vec2", 20, 2),
        ("vector3", "vec3", 21, 3),
        ("vector4", "vec4", 22, 4),
        ("quat", "quat", 23, 4),
    ] {
        let constructor = lua.create_function(move |lua, args: MultiValue| {
            if args.len() != count {
                return Err(mlua::Error::runtime(format!(
                    "{name} expects {count} numbers"
                )));
            }
            construct(lua, args, tag)
        })?;
        globals.raw_set(name, &constructor)?;
        if name != alias {
            globals.raw_set(alias, constructor)?;
        }
    }
    let generic = lua.create_function(|lua, mut args: MultiValue| match args.len() {
        1 => lua
            .coerce_number(args.pop_front().unwrap_or(Value::Nil))?
            .map(Value::Number)
            .ok_or_else(|| mlua::Error::runtime("vector expects numbers")),
        count @ 2..=4 => lua
            .create_userdata(construct(lua, args, 18 + count as i8)?)
            .map(Value::UserData),
        _ => Err(mlua::Error::runtime(
            "vector expects between 1 and 4 numbers",
        )),
    })?;
    globals.raw_set("vector", &generic)?;
    globals.raw_set("vec", generic)?;
    Ok(())
}

fn construct(lua: &Lua, args: MultiValue, tag: i8) -> mlua::Result<Vector> {
    let mut components = [0.0; 4];
    for (component, arg) in components.iter_mut().zip(args) {
        *component =
            lua.coerce_number(arg)?
                .ok_or_else(|| mlua::Error::runtime("vector expects numbers"))? as f32;
    }
    if tag == 23 {
        components.rotate_left(1);
    }
    Ok(Vector { tag, components })
}
