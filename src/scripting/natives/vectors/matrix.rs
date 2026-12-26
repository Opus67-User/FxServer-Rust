use mlua::{
    Error, IntoLua, IntoLuaMulti, Lua, MetaMethod, MultiValue, Result, UserData, UserDataFields,
    UserDataMethods, Value,
};

use super::{Vector, index::integer_index, location, math, vector};
use crate::scripting::library::argument_error;

/// Columns of a CfxLua matrix. Unused components stay zero.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::scripting) struct Matrix {
    columns: usize,
    rows: usize,
    data: [[f32; 4]; 4],
}

pub(super) fn matrix(value: &Value) -> Option<Matrix> {
    match value {
        Value::UserData(data) => data.borrow::<Matrix>().ok().map(|value| *value),
        _ => None,
    }
}

impl Matrix {
    fn diagonal(columns: usize, rows: usize, value: f32) -> Self {
        let mut data = [[0.0; 4]; 4];
        for (index, column) in data.iter_mut().enumerate().take(columns.min(rows)) {
            column[index] = value;
        }
        Self {
            columns,
            rows,
            data,
        }
    }

    fn resized(self, columns: usize, rows: usize) -> Self {
        let mut result = Self::diagonal(columns, rows, 1.0);
        for (target, source) in result
            .data
            .iter_mut()
            .zip(self.data)
            .take(self.columns.min(columns))
        {
            let shared = self.rows.min(rows);
            target[..shared].copy_from_slice(&source[..shared]);
        }
        result
    }

    fn rotation(quaternion: Vector) -> Self {
        let [x, y, z, w] = quaternion.components;
        let mut result = Self::diagonal(4, 4, 1.0);
        for (column, values) in result.data.iter_mut().zip([
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y + w * z),
                2.0 * (x * z - w * y),
            ],
            [
                2.0 * (x * y - w * z),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z + w * x),
            ],
            [
                2.0 * (x * z + w * y),
                2.0 * (y * z - w * x),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]) {
            column[..3].copy_from_slice(&values);
        }
        result
    }

    pub(super) fn quaternion(self) -> Option<Vector> {
        if self.columns != self.rows || self.rows < 3 {
            return None;
        }
        let m = self.data;
        let squares = [
            m[0][0] - m[1][1] - m[2][2],
            m[1][1] - m[0][0] - m[2][2],
            m[2][2] - m[0][0] - m[1][1],
            m[0][0] + m[1][1] + m[2][2],
        ];
        let mut biggest = 3;
        for index in 0..3 {
            if squares[index] > squares[biggest] {
                biggest = index;
            }
        }
        let value = (squares[biggest] + 1.0).sqrt() * 0.5;
        let scale = 0.25 / value;
        let (yz, zx, xy) = (m[1][2] - m[2][1], m[2][0] - m[0][2], m[0][1] - m[1][0]);
        let (sxy, szx, syz) = (m[0][1] + m[1][0], m[2][0] + m[0][2], m[1][2] + m[2][1]);
        let components = match biggest {
            0 => [value, sxy * scale, szx * scale, yz * scale],
            1 => [sxy * scale, value, syz * scale, zx * scale],
            2 => [szx * scale, syz * scale, value, xy * scale],
            _ => [yz * scale, zx * scale, xy * scale, value],
        };
        Some(Vector {
            tag: 23,
            components,
        })
    }

    pub(super) fn column(self, index: i64) -> Option<Vector> {
        let index = usize::try_from(index).ok()?.checked_sub(1)?;
        (index < self.columns).then(|| Vector {
            tag: 18 + self.rows as i8,
            components: self.data[index],
        })
    }

    fn map(mut self, apply: impl Fn(f32) -> f32) -> Self {
        for column in &mut self.data[..self.columns] {
            for value in &mut column[..self.rows] {
                *value = apply(*value);
            }
        }
        self
    }

    fn zip(mut self, other: Self, apply: impl Fn(f32, f32) -> f32) -> Option<Self> {
        if (self.columns, self.rows) != (other.columns, other.rows) {
            return None;
        }
        for (left, right) in self.data.iter_mut().zip(other.data) {
            for (left, right) in left.iter_mut().zip(right) {
                *left = apply(*left, right);
            }
        }
        Some(self)
    }

    fn transform(self, column: [f32; 4]) -> [f32; 4] {
        std::array::from_fn(|row| {
            let term = |i: usize| self.data[i][row] * column[i];
            (term(0) + term(1)) + (term(2) + term(3))
        })
    }

    fn product(self, right: Self) -> Option<Self> {
        (self.columns == right.rows).then(|| Self {
            columns: right.columns,
            rows: self.rows,
            data: right.data.map(|column| self.transform(column)),
        })
    }

    /// Lets a 4x4 matrix move a vector3 as a position.
    fn padded(self, vector: Vector, size: usize) -> Option<[f32; 4]> {
        let mut components = vector.components;
        if vector.tag == 23 {
            return None;
        }
        if vector.dimensions() == 3 && (self.columns, self.rows) == (4, 4) {
            components[3] = 1.0;
        } else if vector.dimensions() != size {
            return None;
        }
        Some(components)
    }

    fn times_vector(self, vector: Vector) -> Option<Vector> {
        let components = self.transform(self.padded(vector, self.columns)?);
        let rows = if self.columns == vector.dimensions() {
            self.rows
        } else {
            3
        };
        let mut result = Vector {
            tag: 18 + rows as i8,
            components,
        };
        result.components[rows..].fill(0.0);
        Some(result)
    }

    fn after_vector(self, vector: Vector) -> Option<Vector> {
        let left = self.padded(vector, self.rows)?;
        let mut components = [0.0; 4];
        for (value, column) in components.iter_mut().zip(self.data).take(self.columns) {
            let term = |i: usize| left[i] * column[i];
            *value = (term(0) + term(1)) + (term(2) + term(3));
        }
        Some(Vector {
            tag: 18 + self.columns as i8,
            components,
        })
    }

    fn minor(self, skip_column: usize, skip_row: usize) -> Self {
        let mut data = [[0.0; 4]; 4];
        let columns = (0..self.columns).filter(|&index| index != skip_column);
        for (target, column) in data.iter_mut().zip(columns) {
            let rows = (0..self.rows).filter(|&index| index != skip_row);
            for (value, row) in target.iter_mut().zip(rows) {
                *value = self.data[column][row];
            }
        }
        Self {
            columns: self.columns - 1,
            rows: self.rows - 1,
            data,
        }
    }

    fn determinant(self) -> f32 {
        if self.columns == 1 {
            return self.data[0][0];
        }
        (0..self.columns)
            .map(|column| {
                let sign = if column % 2 == 0 { 1.0 } else { -1.0 };
                sign * self.data[column][0] * self.minor(column, 0).determinant()
            })
            .sum()
    }

    pub(super) fn inverse(self) -> Option<Self> {
        if self.columns != self.rows {
            return None;
        }
        let scale = self.determinant().recip();
        let mut result = Self::diagonal(self.columns, self.rows, 0.0);
        for (column, target) in result.data.iter_mut().enumerate().take(self.columns) {
            for (row, value) in target.iter_mut().enumerate().take(self.rows) {
                let sign = if (column + row) % 2 == 0 { 1.0 } else { -1.0 };
                *value = sign * self.minor(row, column).determinant() * scale;
            }
        }
        Some(result)
    }
}

fn evaluate(
    lua: &Lua,
    operation: MetaMethod,
    left: &Value,
    right: &Value,
) -> Result<Option<Value>> {
    let scalar = |value| math::scalar(Some(value)).map(|value| value as f32);
    let result = match (matrix(left), matrix(right)) {
        (Some(a), Some(b)) => match operation {
            MetaMethod::Add => a.zip(b, |x, y| x + y),
            MetaMethod::Sub => a.zip(b, |x, y| x - y),
            MetaMethod::Mul => a.product(b),
            MetaMethod::Div => b.inverse().and_then(|inverse| a.product(inverse)),
            _ => None,
        },
        (Some(a), None) => {
            if operation == MetaMethod::Mul
                && let Some(result) = vector(right).and_then(|vector| a.times_vector(vector))
            {
                return result.into_lua(lua).map(Some);
            }
            scalar(right).and_then(|b| match operation {
                MetaMethod::Add => Some(a.map(|x| x + b)),
                MetaMethod::Sub => Some(a.map(|x| x - b)),
                MetaMethod::Mul => Some(a.map(|x| x * b)),
                MetaMethod::Div => Some(a.map(|x| x / b)),
                _ => None,
            })
        }
        (None, Some(b)) => {
            if operation == MetaMethod::Mul
                && let Some(result) = vector(left).and_then(|vector| b.after_vector(vector))
            {
                return result.into_lua(lua).map(Some);
            }
            scalar(left).and_then(|a| match operation {
                MetaMethod::Add => Some(b.map(|x| a + x)),
                MetaMethod::Sub => Some(b.map(|x| a - x)),
                MetaMethod::Mul => Some(b.map(|x| a * x)),
                MetaMethod::Div => Some(b.map(|x| a / x)),
                _ => None,
            })
        }
        (None, None) => None,
    };
    result.map(|matrix| matrix.into_lua(lua)).transpose()
}

fn failure(lua: &Lua, message: &str) -> Error {
    Error::runtime(format!("{}{message}", location(lua, 1)))
}

impl UserData for Matrix {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(MetaMethod::Type, "matrix");
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        for operation in [
            MetaMethod::Add,
            MetaMethod::Sub,
            MetaMethod::Mul,
            MetaMethod::Div,
            MetaMethod::Mod,
            MetaMethod::Pow,
            MetaMethod::IDiv,
        ] {
            methods.add_meta_function(operation, move |lua, (left, right): (Value, Value)| {
                evaluate(lua, operation, &left, &right)?.ok_or_else(|| {
                    failure(
                        lua,
                        "attempt to perform unsupported operation on a matrix value",
                    )
                })
            });
        }
        for operation in [MetaMethod::Lt, MetaMethod::Le] {
            methods.add_meta_function(operation, |lua, _: (Value, Value)| -> Result<()> {
                Err(failure(lua, "attempt to compare two matrix values"))
            });
        }
        methods.add_meta_function(MetaMethod::Concat, |lua, _: (Value, Value)| -> Result<()> {
            Err(failure(lua, "attempt to concatenate a matrix value"))
        });
        methods.add_meta_function(MetaMethod::Eq, |_, (left, right): (Value, Value)| {
            Ok(matrix(&left) == matrix(&right))
        });
        methods.add_meta_method(MetaMethod::Unm, |_, value, ()| Ok(value.map(|x| -x)));
        methods.add_meta_method(MetaMethod::Len, |_, value, ()| Ok(value.columns));
        methods.add_meta_method(MetaMethod::Call, |lua, value, _: MultiValue| {
            (1..=value.columns as i64)
                .filter_map(|index| value.column(index))
                .map(|column| column.into_lua(lua))
                .collect::<Result<MultiValue>>()
        });
        methods.add_meta_method(MetaMethod::Index, |lua, value, key: Value| {
            column_index(&key)
                .and_then(|index| value.column(index))
                .ok_or_else(|| failure(lua, "attempt to index a matrix value"))
        });
        methods.add_meta_method_mut(
            MetaMethod::NewIndex,
            |lua, target, (key, column): (Value, Value)| {
                let index = column_index(&key)
                    .and_then(|index| usize::try_from(index).ok())
                    .filter(|index| (1..=(target.columns + 1).min(4)).contains(index));
                let column = vector(&column)
                    .filter(|column| column.tag != 23 && column.dimensions() == target.rows);
                let (Some(index), Some(column)) = (index, column) else {
                    return Err(failure(lua, "attempt to index a matrix value"));
                };
                target.data[index - 1] = column.components;
                target.columns = target.columns.max(index);
                Ok(())
            },
        );
        methods.add_meta_method(MetaMethod::ToString, |_, value, ()| {
            let columns: Vec<String> = value.data[..value.columns]
                .iter()
                .map(|column| {
                    let values: Vec<String> = column[..value.rows]
                        .iter()
                        .map(|value| super::display(*value))
                        .collect();
                    format!("({})", values.join(", "))
                })
                .collect();
            Ok(format!(
                "mat{}x{}({})",
                value.columns,
                value.rows,
                columns.join(", ")
            ))
        });
    }
}

fn column_index(key: &Value) -> Option<i64> {
    match key {
        Value::Integer(index) => Some(*index),
        Value::Number(index) => Some(integer_index(*index)),
        _ => None,
    }
}

/// Reads one column from a vector or a list of numbers.
fn column(value: &Value) -> Result<Option<(usize, [f32; 4])>> {
    if let Some(vector) = vector(value).filter(|vector| vector.tag != 23) {
        return Ok(Some((vector.dimensions(), vector.components)));
    }
    let Value::Table(table) = value else {
        return Ok(None);
    };
    let length = table.raw_len();
    if !(2..=4).contains(&length) {
        return Ok(None);
    }
    let mut components = [0.0; 4];
    for (index, component) in components.iter_mut().enumerate().take(length) {
        let Some(value) = math::scalar(Some(&table.raw_get(index + 1)?)) else {
            return Ok(None);
        };
        *component = value as f32;
    }
    Ok(Some((length, components)))
}

fn construct(
    lua: &Lua,
    name: &str,
    size: Option<(usize, usize)>,
    args: &MultiValue,
) -> Result<Matrix> {
    let (columns, rows) = size.unwrap_or((4, 4));
    let invalid = || failure(lua, "invalid matrix structure");
    let Some(first) = args.front() else {
        return Ok(Matrix::diagonal(columns, rows, 1.0));
    };
    if args.len() == 1 {
        if let Some(value) = math::scalar(Some(first)) {
            return Ok(Matrix::diagonal(columns, rows, value as f32));
        }
        if let Some(matrix) = matrix(first) {
            return Ok(size.map_or(matrix, |(columns, rows)| matrix.resized(columns, rows)));
        }
        if let Some(quaternion) = vector(first).filter(|vector| vector.tag == 23) {
            return match (columns, rows) {
                (3, 3) | (4, 4) => Ok(Matrix::rotation(quaternion).resized(columns, rows)),
                _ => Err(invalid()),
            };
        }
    }
    let nested = match first {
        Value::Table(table) if args.len() == 1 => table
            .sequence_values::<Value>()
            .take(4)
            .collect::<Result<Vec<_>>>()?,
        _ => args.iter().take(4).cloned().collect(),
    };
    let mut data = Vec::with_capacity(4);
    for value in &nested {
        match column(value)? {
            Some(column) => data.push(column),
            None if size.is_none() && data.is_empty() && !matches!(value, Value::Table(_)) => {
                return Err(failure(
                    lua,
                    &format!("bad argument #1 to '{name}' (invalid vector type)"),
                ));
            }
            None => return Err(invalid()),
        }
    }
    let (columns, rows) = match size {
        Some(size) => size,
        None => (data.len(), data.first().map_or(0, |column| column.0)),
    };
    let fits = data.len() >= columns.max(2)
        && data.iter().take(columns).all(|(length, _)| {
            if size.is_some() {
                *length >= rows
            } else {
                *length == rows
            }
        });
    if !fits {
        return Err(invalid());
    }
    let mut result = Matrix::diagonal(columns, rows, 0.0);
    for (target, (_, source)) in result.data.iter_mut().zip(data).take(columns) {
        target[..rows].copy_from_slice(&source[..rows]);
    }
    Ok(result)
}

pub(super) fn register(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let mut sizes = vec![("mat".to_owned(), None)];
    for columns in 2..=4 {
        for rows in 2..=4 {
            sizes.push((format!("mat{columns}x{rows}"), Some((columns, rows))));
        }
    }
    for (name, size) in sizes {
        let label = name.clone();
        let constructor =
            lua.create_function(move |lua, args: MultiValue| construct(lua, &label, size, &args))?;
        if let Some((columns, rows)) = size
            && columns == rows
        {
            globals.raw_set(format!("mat{columns}"), &constructor)?;
        }
        globals.raw_set(name, constructor)?;
    }
    Ok(())
}

pub(super) fn quaternion_error(lua: &Lua, args: &MultiValue) -> Error {
    argument_error(lua, "quat", 1, "matrix3x3 or matrix4x4", args)
}

/// Continues `pairs`, `ipairs` and `next` over the columns.
pub(super) fn advance(lua: &Lua, value: Matrix, key: Option<i64>) -> Result<MultiValue> {
    let index = key.unwrap_or(0).wrapping_add(1);
    match value.column(index) {
        Some(column) => (index, column).into_lua_multi(lua),
        None => (Value::Nil, Value::Nil).into_lua_multi(lua),
    }
}
