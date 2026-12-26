use super::Vector;
use mlua::{IntoLua, Lua, Value};

impl Vector {
    pub(super) fn index(self, lua: &Lua, key: Value) -> mlua::Result<Value> {
        let index = match key {
            Value::String(key) => return self.index_name(lua, &key.as_bytes()),
            Value::Integer(index) => index as i32,
            Value::Number(index) => integer_index(index) as i32,
            _ => 0,
        };
        if (1..=self.dimensions() as i32).contains(&index) {
            Ok(number(self.components[(index - 1) as usize]))
        } else {
            Err(mlua::Error::runtime("attempt to index a vector value"))
        }
    }

    fn index_name(self, lua: &Lua, raw_name: &[u8]) -> mlua::Result<Value> {
        let name = raw_name.split(|byte| *byte == 0).next().unwrap_or_default();
        match name {
            b"n" if raw_name.len() == 1 => return Ok(Value::Integer(self.dimensions() as i64)),
            b"dim" if raw_name.len() <= 4 => return Ok(Value::Integer(self.dimensions() as i64)),
            b"axis" if self.tag == 23 => return self.quaternion_axis(lua),
            b"angle" if self.tag == 23 => return Ok(Value::Number(self.quaternion_angle())),
            [letter] if raw_name.len() == 1 => {
                let index = match letter {
                    b'x' | b'r' | b'1' => 0,
                    b'y' | b'g' | b'2' => 1,
                    b'z' | b'b' | b'3' => 2,
                    b'w' | b'a' | b'4' => 3,
                    _ => return Ok(Value::Nil),
                };
                if index < self.dimensions() {
                    return Ok(number(self.components[index]));
                }
            }
            key if !key.is_empty() && raw_name.len() <= 4 => {
                let mut components = [0.0; 4];
                for (component, letter) in components.iter_mut().zip(key) {
                    let index = match letter {
                        b'x' => 0,
                        b'y' => 1,
                        b'z' => 2,
                        b'w' => 3,
                        _ => return Ok(Value::Nil),
                    };
                    if index >= self.dimensions() {
                        return Ok(Value::Nil);
                    }
                    *component = self.components[index];
                }
                if key.len() == 1 {
                    return Ok(number(components[0]));
                }
                let result = Self {
                    tag: 18 + key.len() as i8,
                    components,
                };
                return result.into_lua(lua);
            }
            _ => {}
        }
        Ok(Value::Nil)
    }

    fn quaternion_axis(self, lua: &Lua) -> mlua::Result<Value> {
        let [x, y, z, w] = self.components;
        let square = 1.0 - w * w;
        let axis = if square <= 0.0 {
            [0.0, 0.0, 1.0]
        } else {
            let scale = square.sqrt().recip();
            [x * scale, y * scale, z * scale]
        };
        Self::xyz(axis).into_lua(lua)
    }

    fn quaternion_angle(self) -> f64 {
        let [x, y, z, w] = self.components;
        let radians = if w.abs() > 0.877_582_55 {
            let angle = 2.0 * (x * x + y * y + z * z).sqrt().asin();
            if w < 0.0 {
                std::f32::consts::TAU - angle
            } else {
                angle
            }
        } else {
            2.0 * w.acos()
        };
        f64::from(radians).to_degrees()
    }
}

pub(super) fn integer_index(value: f64) -> i64 {
    if (i64::MIN as f64..-(i64::MIN as f64)).contains(&value) {
        value.floor() as i64
    } else {
        0
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    crate::scripting::library::hide_metatable(lua, Vector::xyz([0.0; 3]).into_lua(lua)?)?;
    crate::scripting::library::hide_metatable(lua, super::matrix::empty().into_lua(lua)?)?;
    let is_vector = lua.create_function(|_, value: Value| Ok(super::vector(&value).is_some()))?;
    let is_matrix =
        lua.create_function(|_, value: Value| Ok(super::matrix::matrix(&value).is_some()))?;
    let next_column = lua.create_function(|lua, (value, key): (Value, Option<i64>)| {
        let matrix =
            super::matrix::matrix(&value).ok_or_else(|| mlua::Error::runtime("matrix expected"))?;
        super::matrix::advance(lua, matrix, key)
    })?;
    let next = lua.create_function(|_, (value, key, raw): (Value, Value, bool)| {
        let v = super::vector(&value).ok_or_else(|| mlua::Error::runtime("vector expected"))?;
        let previous = match key {
            Value::Nil => 0,
            Value::Integer(i) => i,
            Value::Number(n) => integer_index(n),
            _ => return Ok((Value::Nil, Value::Nil)),
        };
        let index = if raw {
            previous
        } else {
            previous.wrapping_add(1)
        };
        let component = index as i32;
        if (1..=v.dimensions() as i32).contains(&component) {
            Ok((
                Value::Integer(index),
                number(v.components[(component - 1) as usize]),
            ))
        } else {
            Ok((Value::Nil, Value::Nil))
        }
    })?;
    let metafield = lua.create_function(|_, (value, name): (Value, mlua::LuaString)| {
        super::metafield(&value, name.to_str()?.as_ref())
    })?;
    crate::scripting::builtin::ITERATION.load(lua)?.call::<()>((
        is_vector,
        next,
        metafield,
        is_matrix,
        next_column,
    ))
}

fn number(component: f32) -> Value {
    Value::Number(f64::from(component))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_indices_and_writes() {
        let lua = Lua::new();
        super::super::register(&lua).unwrap();
        for (constructor, past_end) in [
            ("vector2(11, 22)", 3),
            ("vector3(11, 22, 33)", 4),
            ("vector4(11, 22, 33, 44)", 5),
            ("quat(44, 11, 22, 33)", 5),
        ] {
            let past_end = past_end.to_string();
            for key in [
                "0",
                &past_end,
                "-1",
                "9223372036854775808.0",
                "0/0",
                "nil",
                "false",
                "{}",
            ] {
                let script = format!("local v = {constructor}; return v[{key}]");
                let error = lua.load(&script).exec().unwrap_err().to_string();
                assert!(
                    error.contains("attempt to index a vector value"),
                    "{script}: {error}"
                );
            }
            for key in ["'x'", "'unknown'", "1"] {
                let script = format!("local v = {constructor}; v[{key}] = 9");
                let error = lua.load(&script).exec().unwrap_err().to_string();
                assert!(
                    error.contains("attempt to mutate a vector value"),
                    "{script}: {error}"
                );
            }
        }
    }
}
