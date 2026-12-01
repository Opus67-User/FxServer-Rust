use std::{cell::RefCell, rc::Rc};

use mlua::{Function, Lua, LuaString, MultiValue, Table, Value};
use serde::{Deserialize, de::IgnoredAny};

use super::arguments::scalar_argument;

const MAX_SHAPES: usize = 1 << 16;
const MAX_POINTS: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Circle,
    Cuboid,
    Cylinder,
    Polygon,
    Rectangle,
    Sphere,
}

impl Kind {
    fn data_len(self) -> usize {
        match self {
            Self::Circle => 3,
            Self::Cuboid | Self::Rectangle => 6,
            Self::Cylinder => 5,
            Self::Polygon => 2,
            Self::Sphere => 4,
        }
    }

    fn extent_fields(self) -> &'static [usize] {
        match self {
            Self::Circle => &[2],
            Self::Cuboid => &[3, 4, 5],
            Self::Cylinder | Self::Rectangle => &[3, 4],
            Self::Polygon => &[],
            Self::Sphere => &[3],
        }
    }
}

struct Shape {
    kind: Kind,
    data: [f32; 6],
    points: Vec<[f32; 2]>,
    disabled_types: u64,
}

impl Shape {
    fn contains(&self, [x, y, z]: [f32; 3]) -> bool {
        let [center_x, center_y, center_z, width, depth, height] = self.data;
        let (dx, dy, dz) = (x - center_x, y - center_y, z - center_z);
        let distance_squared = dx * dx + dy * dy;
        match self.kind {
            Kind::Circle => {
                let [_, _, radius, ..] = self.data;
                distance_squared <= radius * radius
            }
            Kind::Cuboid => {
                within(x, center_x, width)
                    && within(y, center_y, depth)
                    && within(z, center_z, height)
            }
            Kind::Cylinder => {
                let [_, _, _, radius, height, _] = self.data;
                let half_height = height * 0.5;
                !(dz < -half_height || dz > half_height) && distance_squared <= radius * radius
            }
            Kind::Polygon => {
                let [min_z, max_z, ..] = self.data;
                if z < min_z || z > max_z {
                    return false;
                }
                let mut inside = false;
                let mut previous = self.points[self.points.len() - 1];
                for &[ax, ay] in &self.points {
                    let [bx, by] = previous;
                    if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
                        inside = !inside;
                    }
                    previous = [ax, ay];
                }
                inside
            }
            Kind::Rectangle => {
                let [.., heading] = self.data;
                let (sin, cos) = heading.sin_cos();
                within(dx * cos + dy * sin, 0.0, width) && within(-dx * sin + dy * cos, 0.0, depth)
            }
            Kind::Sphere => {
                let [_, _, _, radius, ..] = self.data;
                distance_squared + dz * dz <= radius * radius
            }
        }
    }
}

fn within(value: f32, center: f32, width: f32) -> bool {
    let half = width * 0.5;
    value >= center - half && value <= center + half
}

#[derive(Default)]
pub(in crate::scripting) struct Shapes {
    slots: Vec<Option<Shape>>,
    free: Vec<usize>,
    point_count: usize,
}

impl Shapes {
    fn add(&mut self, kind: Kind, data: [f32; 6], points: Vec<[f32; 2]>) -> i32 {
        if !data.iter().all(|value| value.is_finite())
            || kind.extent_fields().iter().any(|&field| data[field] < 0.0)
            || (kind == Kind::Polygon && points.len() < 3)
            || self.point_count + points.len() > MAX_POINTS
            || !points.iter().flatten().all(|value| value.is_finite())
        {
            return -1;
        }
        let id = if let Some(id) = self.free.pop() {
            id
        } else if self.slots.len() < MAX_SHAPES {
            self.slots.push(None);
            self.slots.len() - 1
        } else {
            return -1;
        };
        self.point_count += points.len();
        self.slots[id] = Some(Shape {
            kind,
            data,
            points,
            disabled_types: 0,
        });
        id as i32
    }

    fn get(&self, id: i32) -> Option<&Shape> {
        self.slots.get(id as usize)?.as_ref()
    }

    fn delete(&mut self, id: i32) -> bool {
        if let Some(shape) = self.slots.get_mut(id as usize).and_then(Option::take) {
            self.point_count -= shape.points.len();
            self.free.push(id as usize);
            return true;
        }
        false
    }

    fn set_type(&mut self, id: i32, entity_type: i32, enabled: bool) {
        let mask = 1_u64.checked_shl(entity_type as u32).unwrap_or(0);
        if let Some(Some(shape)) = self.slots.get_mut(id as usize) {
            if enabled {
                shape.disabled_types &= !mask;
            } else {
                shape.disabled_types |= mask;
            }
        }
    }
}

fn flag(value: bool) -> Value {
    if value {
        Value::Integer(1)
    } else {
        Value::Boolean(false)
    }
}

fn word(convert: &Function, value: Value) -> mlua::Result<i32> {
    convert.call(value)
}

fn floats(
    convert: &Function,
    arguments: impl IntoIterator<Item = Value>,
    count: usize,
) -> mlua::Result<[f32; 6]> {
    let mut result = [0.0; 6];
    let mut arguments = arguments.into_iter();
    for slot in &mut result[..count] {
        *slot = f32::from_bits(word(convert, arguments.next().unwrap_or(Value::Nil))? as u32);
    }
    Ok(result)
}

fn coordinate(value: Value) -> Option<f32> {
    match value {
        Value::Integer(value) => Some(value as f32),
        Value::Number(value) => Some(value as f32),
        _ => None,
    }
}

fn points_from_table(value: Value, limit: usize) -> mlua::Result<Vec<[f32; 2]>> {
    let Value::Table(table) = value else {
        return Ok(Vec::new());
    };
    let length = table.raw_len();
    if length / 2 > limit {
        return Ok(Vec::new());
    }
    for pair in table.pairs::<Value, Value>() {
        if !matches!(pair?, (Value::Integer(i), _) if i > 0 && i as usize <= length) {
            return Ok(Vec::new());
        }
    }
    let mut points = Vec::new();
    for index in (1..length).step_by(2) {
        let (Some(x), Some(y)) = (
            coordinate(table.raw_get(index)?),
            coordinate(table.raw_get(index + 1)?),
        ) else {
            break;
        };
        points.push([x, y]);
    }
    Ok(points)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Coordinate {
    Number(f32),
    Other(IgnoredAny),
}

fn points_from_bytes(bytes: &[u8], limit: usize) -> Vec<[f32; 2]> {
    let length = match bytes {
        [tag @ 0x90..=0x9f, ..] => (tag & 0x0f) as usize,
        [0xdc, hi, lo, ..] => u16::from_be_bytes([*hi, *lo]) as usize,
        [0xdd, a, b, c, d, ..] => u32::from_be_bytes([*a, *b, *c, *d]) as usize,
        _ => return Vec::new(),
    };
    if length / 2 > limit || length >= bytes.len() {
        return Vec::new();
    }
    let Ok(values) = rmp_serde::from_slice::<Vec<Coordinate>>(bytes) else {
        return Vec::new();
    };
    values
        .as_chunks::<2>()
        .0
        .iter()
        .map_while(|pair| match pair {
            [Coordinate::Number(x), Coordinate::Number(y)] => Some([*x, *y]),
            _ => None,
        })
        .collect()
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    shapes: &Rc<RefCell<Shapes>>,
) -> mlua::Result<Function> {
    for (name, kind, create, get, matches) in [
        (
            "Circle",
            Kind::Circle,
            0xb9c5_ac6d,
            0x1dc0_d547,
            0xaaeb_581a,
        ),
        (
            "Cuboid",
            Kind::Cuboid,
            0x79ae_8777,
            0x9d0b_c07c,
            0x80a7_b8df,
        ),
        (
            "Cylinder",
            Kind::Cylinder,
            0x59ad_59ac,
            0x83b7_9cda,
            0xa9cc_9f3d,
        ),
        (
            "Polygon",
            Kind::Polygon,
            0x1b05_5f04,
            0xcd8b_fe8d,
            0x91e0_1b1e,
        ),
        (
            "Rectangle",
            Kind::Rectangle,
            0x58c3_f669,
            0xed8b_05df,
            0xae0f_25ea,
        ),
        (
            "Sphere",
            Kind::Sphere,
            0xb671_0acb,
            0xff94_c6db,
            0xc53e_0758,
        ),
    ] {
        let store = Rc::clone(shapes);
        let convert = scalar_argument(lua, create)?;
        globals.raw_set(
            format!("CreateColshape{name}"),
            lua.create_function(move |_, arguments: MultiValue| {
                let mut arguments = arguments.into_iter();
                let data = floats(&convert, arguments.by_ref(), kind.data_len())?;
                let points = if kind == Kind::Polygon {
                    let remaining = MAX_POINTS - store.borrow().point_count;
                    points_from_table(arguments.next().unwrap_or(Value::Nil), remaining)?
                } else {
                    Vec::new()
                };
                Ok(store.borrow_mut().add(kind, data, points))
            })?,
        )?;

        let store = Rc::clone(shapes);
        let convert = scalar_argument(lua, get)?;
        globals.raw_set(
            format!("GetColshape{name}Data"),
            lua.create_function(move |_, id: Value| {
                let id = word(&convert, id)?;
                let store = store.borrow();
                let shape = store.get(id).filter(|shape| shape.kind == kind);
                let data = shape.map_or([0.0; 6], |shape| shape.data);
                Ok(std::iter::once(flag(shape.is_some()))
                    .chain(
                        data.into_iter()
                            .take(kind.data_len())
                            .map(|value| Value::Number(f64::from(value))),
                    )
                    .collect::<MultiValue>())
            })?,
        )?;

        let store = Rc::clone(shapes);
        let convert = scalar_argument(lua, matches)?;
        globals.raw_set(
            format!("IsColshape{name}"),
            lua.create_function(move |_, id: Value| {
                let id = word(&convert, id)?;
                Ok(flag(
                    store
                        .borrow()
                        .get(id)
                        .is_some_and(|shape| shape.kind == kind),
                ))
            })?,
        )?;
    }

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0x9a2e_c46d)?;
    globals.raw_set(
        "DoesColshapeExist",
        lua.create_function(move |_, id: Value| {
            let id = word(&convert, id)?;
            Ok(flag(store.borrow().get(id).is_some()))
        })?,
    )?;

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0x16b9_f12b)?;
    globals.raw_set(
        "DeleteColshape",
        lua.create_function(move |_, id: Value| {
            let id = word(&convert, id)?;
            Ok(if store.borrow_mut().delete(id) {
                Value::Integer(0x7fed_cafe)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0x324d_cfa6)?;
    globals.raw_set(
        "IsPointInsideColshape",
        lua.create_function(move |_, (id, x, y, z): (Value, Value, Value, Value)| {
            let id = word(&convert, id)?;
            let [x, y, z, ..] = floats(&convert, [x, y, z], 3)?;
            Ok(flag(
                store
                    .borrow()
                    .get(id)
                    .is_some_and(|shape| shape.contains([x, y, z])),
            ))
        })?,
    )?;

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0xb5b2_2c62)?;
    globals.raw_set(
        "IsColshapeEntityTypeSet",
        lua.create_function(move |_, (id, entity_type): (Value, Value)| {
            let id = word(&convert, id)?;
            let mask = 1_u64
                .checked_shl(word(&convert, entity_type)? as u32)
                .unwrap_or(0);
            Ok(flag(
                store
                    .borrow()
                    .get(id)
                    .is_some_and(|shape| (shape.disabled_types & mask) == 0),
            ))
        })?,
    )?;

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0xb3a4_d128)?;
    globals.raw_set(
        "SetColshapeEntityType",
        lua.create_function(
            move |_, (id, entity_type, enabled): (Value, Value, Value)| {
                let id = word(&convert, id)?;
                let entity_type = word(&convert, entity_type)?;
                let enabled = word(&convert, enabled)? as u8 != 0;
                store.borrow_mut().set_type(id, entity_type, enabled);
                Ok(false)
            },
        )?,
    )?;

    let store = Rc::clone(shapes);
    let convert = scalar_argument(lua, 0x1b05_5f04)?;
    lua.create_function(
        move |_, (min_z, max_z, bytes, length): (Value, Value, Option<LuaString>, Value)| {
            let data = floats(&convert, [min_z, max_z], 2)?;
            let length = word(&convert, length)? as u32 as usize;
            let remaining = MAX_POINTS - store.borrow().point_count;
            let points = bytes
                .as_ref()
                .and_then(|bytes| {
                    bytes
                        .as_bytes()
                        .get(..length)
                        .map(|data| points_from_bytes(data, remaining))
                })
                .unwrap_or_default();
            Ok(store.borrow_mut().add(Kind::Polygon, data, points))
        },
    )
}
