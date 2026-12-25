mod arithmetic;
mod constructors;
mod glm;
mod index;
mod math;

use mlua::{
    AnyUserData, Function, IntoLua, Lua, MetaMethod, Table, UserDataMethods, UserDataRegistry,
    Value,
};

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

fn location(lua: &Lua, level: usize) -> String {
    lua.inspect_stack(level, |frame| {
        Some(format!(
            "{}:{}: ",
            frame.source().short_src?,
            frame.current_line()?
        ))
    })
    .flatten()
    .unwrap_or_default()
}

impl IntoLua for Vector {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        let Some(cache) = lua.named_registry_value::<Option<Table>>("resource.vectors")? else {
            return lua.create_any_userdata(self).map(Value::UserData);
        };
        let mut key = [0u8; 17];
        key[0] = self.tag as u8;
        for (slot, value) in key[1..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.components())
        {
            if value.is_nan() {
                return lua.create_any_userdata(self).map(Value::UserData);
            }
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let key = lua.create_string(key)?;
        let existing: Value = cache.raw_get(&key)?;
        if !existing.is_nil() {
            return Ok(existing);
        }
        let value = lua.create_any_userdata(self)?;
        cache.raw_set(key, &value)?;
        Ok(Value::UserData(value))
    }
}

impl Vector {
    fn register(methods: &mut UserDataRegistry<Self>) {
        arithmetic::binary(methods);
        methods.add_meta_method(MetaMethod::Index, |lua, value, key| value.index(lua, key));
        methods.add_meta_method(MetaMethod::NewIndex, |_, _, _: (Value, Value)| {
            Err::<(), _>(mlua::Error::runtime("attempt to mutate a vector value"))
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
            use std::fmt::Write;

            let mut output = String::with_capacity(64);
            let append = |output: &mut String, v: f32| {
                if v.is_nan() {
                    output.push_str(if v.is_sign_negative() {
                        "-nan(ind)"
                    } else {
                        "nan"
                    });
                } else {
                    write!(output, "{v:.6}").unwrap();
                }
            };
            let quaternion = value.tag == 23;
            let dimensions = if quaternion {
                output.push_str("quat(");
                append(&mut output, value.components[3]);
                output.push_str(", {");
                3
            } else {
                write!(output, "vec{}(", value.dimensions()).unwrap();
                value.dimensions()
            };
            for (index, &component) in value.components[..dimensions].iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                append(&mut output, component);
            }
            output.push_str(if quaternion { "})" } else { ")" });
            Ok(output)
        });
        arithmetic::register(methods);
    }
}

fn vector(value: &Value) -> Option<Vector> {
    if let Value::UserData(data) = value {
        return data.borrow::<Vector>().ok().map(|value| *value);
    }
    None
}

fn metafield(value: &Value, name: &str) -> mlua::Result<Value> {
    match value {
        Value::Table(table) => match table.metatable() {
            Some(mt) => mt.raw_get(name),
            None => Ok(Value::Nil),
        },
        Value::UserData(data) if !data.is::<Vector>() => data.metatable()?.get(name),
        _ => Ok(Value::Nil),
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    lua.register_userdata_type::<Vector>(Vector::register)?;
    let cache = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.raw_set("__mode", "v")?;
    cache.set_metatable(Some(meta))?;
    lua.set_named_registry_value("resource.vectors", cache)?;
    math::register(lua)?;
    index::register(lua)?;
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
    constructors::register(lua)?;
    glm::register(lua)
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn measure_vector_tostring() {
        let lua = mlua::Lua::new();
        super::register(&lua).unwrap();
        let run = lua
            .load(
                r#"
            local a, b = vec2(-0.0, math.huge), vec3(36, -3, -19)
            local c, d = vec4(0.707107, 0.707107, 0, 0), quat(-12, 6, 24, 12)
            local tostring = tostring
            return function(n)
                local sum = 0
                for i = 1, n do
                    sum = sum + #tostring(a) + #tostring(b) + #tostring(c) + #tostring(d)
                end
                return sum
            end, tostring(a), tostring(b), tostring(c), tostring(d)
        "#,
            )
            .eval::<(mlua::Function, String, String, String, String)>()
            .unwrap();
        let reference = include_str!("../../../tests/fixtures/cfx_vector_math/stock.records");
        let mut bytes = 0;
        for (case, actual) in [
            ("negative-zero", run.1),
            ("v3-cross", run.2),
            ("slerp-v4", run.3),
            ("quat-cross", run.4),
        ] {
            let expected = reference
                .lines()
                .find(|line| line.split_whitespace().nth(1) == Some(case))
                .unwrap()
                .splitn(4, ' ')
                .nth(3)
                .unwrap();
            assert_eq!(actual, expected);
            bytes += actual.len();
        }
        let start = std::time::Instant::now();
        for _ in 0..100 {
            assert_eq!(run.0.call::<usize>(5000).unwrap(), bytes * 5000);
        }
        println!("elapsed={:?} bytes={}", start.elapsed(), bytes * 500000);
    }

    #[test]
    fn matches_pinned_cfxlua_vector_probe() {
        let lua = crate::scripting::new_vm().unwrap();
        super::register(&lua).unwrap();
        let checked = lua
            .load(include_str!("vectors/probe.lua"))
            .set_name("Vector probe")
            .eval::<usize>()
            .unwrap();
        assert_eq!(checked, 65);
    }
}
