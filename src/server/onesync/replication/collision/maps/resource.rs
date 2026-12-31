use std::collections::HashMap;

use anyhow::{Context, Result, ensure};

use super::{
    super::{props::SAME_PLACE, subtract, tree::Bounds},
    Point, Triangle, dot,
};
use crate::hash::rage_hash;

const HEADER: usize = 16;
const MAX_UNPACKED: usize = 256 * 1024 * 1024;
const MAX_TRIANGLES: usize = 5_000_000;
const MAX_BOUND_DEPTH: usize = 16;
const COMPOSITE: u8 = 10;
const BOX: u8 = 3;
const GEOMETRY: [u8; 2] = [4, 8];
const MAP_WEAPON: u32 = 1 << 1;
const FIXED_ARCHETYPE: u32 = 1 << 5;
const OBJECT_ARCHETYPE: u32 = 1 << 17;
const DOOR_ARCHETYPE: u32 = 1 << 26;
const SCRIPTED_MAP: u32 = 1;
const DRAWABLE_BOUND: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Transform([Point; 4]);

#[derive(Clone, Copy)]
pub(in super::super) struct Entity {
    pub(in super::super) position: Point,
    pub(in super::super) rotation: [f32; 4],
    pub(in super::super) scale: [f32; 2],
}

pub(super) struct Placement {
    pub(super) archetype: u32,
    pub(super) entity: Entity,
    pub(super) interior: bool,
    pub(super) active: bool,
}

#[derive(Default)]
pub(super) struct Archetypes {
    pub(super) movable: HashMap<u32, bool>,
    pub(super) interiors: HashMap<u32, Vec<(u32, Entity)>>,
}

impl Transform {
    pub(super) const IDENTITY: Self =
        Self([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0., 0., 0.]]);

    pub(in super::super) fn rotate(self, [x, y, z]: Point) -> Point {
        let [a, b, c, _] = self.0;
        std::array::from_fn(|i| x * a[i] + y * b[i] + z * c[i])
    }

    pub(in super::super) fn origin(self) -> Point {
        self.0[3]
    }

    pub(in super::super) fn to_local(self, direction: Point) -> Point {
        std::array::from_fn(|i| {
            let row = self.0[i];
            dot(direction, row) / dot(row, row)
        })
    }

    pub(in super::super) fn is_invertible(self) -> bool {
        self.0[..3].iter().all(|&row| dot(row, row) > 1e-6)
    }

    pub(in super::super) fn apply(self, point: Point) -> Point {
        let rotated = self.rotate(point);
        std::array::from_fn(|i| rotated[i] + self.0[3][i])
    }

    pub(super) fn then(self, parent: Self) -> Self {
        let [a, b, c, origin] = self.0;
        Self([
            parent.rotate(a),
            parent.rotate(b),
            parent.rotate(c),
            parent.apply(origin),
        ])
    }

    pub(in super::super) fn shares_origin(self, other: Self) -> bool {
        let step = subtract(self.origin(), other.origin());
        dot(step, step) <= SAME_PLACE.powi(2)
    }

    pub(super) fn distance(self) -> f32 {
        let [x, y, _] = self.0[3];
        x.hypot(y)
    }
}

impl Entity {
    pub(in super::super) fn transform(&self, interior: bool) -> Transform {
        let [x, y, z, w] = self.rotation;
        let sign = if interior { 1. } else { -1. };
        let [x, y, z] = [x * sign, y * sign, z * sign];
        let [flat, tall] = self.scale;
        Transform([
            [
                (1. - 2. * (y * y + z * z)) * flat,
                2. * (x * y + z * w) * flat,
                2. * (x * z - y * w) * flat,
            ],
            [
                2. * (x * y - z * w) * flat,
                (1. - 2. * (x * x + z * z)) * flat,
                2. * (y * z + x * w) * flat,
            ],
            [
                2. * (x * z + y * w) * tall,
                2. * (y * z - x * w) * tall,
                (1. - 2. * (x * x + y * y)) * tall,
            ],
            self.position,
        ])
    }
}

pub(super) fn unpack(bytes: &[u8]) -> Result<Vec<u8>> {
    let header = bytes.get(..HEADER).context("missing resource header")?;
    ensure!(header.starts_with(b"RSC7"), "unsupported resource format");
    let flags = u32::from_le_bytes(header[8..12].try_into()?);
    let size = page_bytes(flags);
    ensure!((1..=MAX_UNPACKED).contains(&size), "invalid resource size");
    let mut data = vec![0; size];
    let mut decoder = miniz_oxide::inflate::core::DecompressorOxide::new();
    let (status, _, written) = miniz_oxide::inflate::core::decompress(
        &mut decoder,
        &bytes[HEADER..],
        &mut data,
        0,
        miniz_oxide::inflate::core::inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
    );
    ensure!(
        written == size
            && matches!(
                status,
                miniz_oxide::inflate::TINFLStatus::Done
                    | miniz_oxide::inflate::TINFLStatus::HasMoreOutput
            ),
        "corrupt resource data"
    );
    Ok(data)
}

fn page_bytes(flags: u32) -> usize {
    let bit = |shift: u32, width: u32| (flags >> shift & ((1 << width) - 1)) as usize;
    let pages = bit(27, 1)
        + (bit(26, 1) << 1)
        + (bit(25, 1) << 2)
        + (bit(24, 1) << 3)
        + (bit(17, 7) << 4)
        + (bit(11, 6) << 5)
        + (bit(7, 4) << 6)
        + (bit(5, 2) << 7)
        + (bit(4, 1) << 8);
    (0x200 << bit(0, 4)) * pages
}

fn bytes<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

fn word(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes(data, offset)?))
}

fn half(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes(data, offset)?))
}

fn vector<const N: usize>(data: &[u8], offset: usize) -> Option<[f32; N]> {
    let mut vector = [0.; N];
    for (i, value) in vector.iter_mut().enumerate() {
        *value = f32::from_le_bytes(bytes(data, offset + 4 * i)?);
    }
    Some(vector)
}

fn pointer(data: &[u8], offset: usize) -> Option<Option<usize>> {
    let address = u64::from_le_bytes(bytes(data, offset)?);
    if address == 0 {
        return Some(None);
    }
    (address >> 28 == 5).then_some(Some((address & 0x0fff_ffff) as usize))
}

pub(super) fn manifest_words(data: &[u8]) -> impl Iterator<Item = u32> + '_ {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_be_bytes(*word))
}

pub(super) fn drawable_bound(data: &[u8]) -> Option<usize> {
    pointer(data, DRAWABLE_BOUND)?
}

pub(super) fn extent(data: &[u8]) -> Option<Bounds> {
    Some(Bounds::around(&[vector(data, 48)?, vector(data, 32)?]))
}

pub(super) fn is_near_origin(data: &[u8], limit: f32) -> bool {
    extent(data).is_some_and(|extent| {
        [extent.min, extent.max]
            .iter()
            .flatten()
            .all(|value| value.abs() < limit)
    })
}

pub(super) fn triangles(
    data: &[u8],
    offset: usize,
    transform: Transform,
    depth: usize,
    output: &mut Vec<Triangle>,
) -> Option<()> {
    let [kind] = bytes(data, offset + 16)?;
    if kind == COMPOSITE {
        if depth == MAX_BOUND_DEPTH {
            return None;
        }
        return composite(data, offset, transform, depth, output);
    }
    if kind == BOX {
        let [material] = bytes(data, offset + 76)?;
        solid_box(
            material,
            vector(data, offset + 48)?,
            vector(data, offset + 32)?,
            transform,
            output,
        );
    } else if GEOMETRY.contains(&kind) {
        geometry(data, offset, transform, output)?;
    }
    Some(())
}

fn composite(
    data: &[u8],
    offset: usize,
    transform: Transform,
    depth: usize,
    output: &mut Vec<Triangle>,
) -> Option<()> {
    let count = usize::from(half(data, offset + 160)?);
    let Some(children) = pointer(data, offset + 112)? else {
        return Some(());
    };
    let matrices = match pointer(data, offset + 120)? {
        Some(matrices) => Some(matrices),
        None => pointer(data, offset + 128)?,
    };
    let flags = pointer(data, offset + 144)?;
    for i in 0..count {
        let Some(child) = pointer(data, children + 8 * i)? else {
            continue;
        };
        if let Some(flags) = flags {
            let flags = word(data, flags + 8 * i)?;
            if flags != 0 && flags & MAP_WEAPON == 0 {
                continue;
            }
        }
        let local = match matrices {
            Some(matrices) => {
                let mut rows = [[0.; 3]; 4];
                for (j, row) in rows.iter_mut().enumerate() {
                    *row = vector(data, matrices + 64 * i + 16 * j)?;
                }
                Transform(rows)
            }
            None => Transform::IDENTITY,
        };
        triangles(data, child, local.then(transform), depth + 1, output)?;
    }
    Some(())
}

fn geometry(
    data: &[u8],
    offset: usize,
    transform: Transform,
    output: &mut Vec<Triangle>,
) -> Option<()> {
    let polygons = word(data, offset + 212)? as usize;
    let (Some(polygon_data), Some(vertices)) =
        (pointer(data, offset + 136)?, pointer(data, offset + 176)?)
    else {
        return Some(());
    };
    let quantum: Point = vector(data, offset + 144)?;
    let center: Point = vector(data, offset + 160)?;
    let vertex_count = word(data, offset + 208)? as usize;
    let materials = pointer(data, offset + 240)?;
    let material_ids = pointer(data, offset + 280)?;
    let [material_count] = bytes(data, offset + 288)?;
    let vertex = |index: u16| -> Option<Point> {
        let index = usize::from(index);
        if index >= vertex_count {
            return None;
        }
        let mut point = [0.; 3];
        for (axis, value) in point.iter_mut().enumerate() {
            let raw = half(data, vertices + 6 * index + 2 * axis)? as i16;
            *value = f32::from(raw) * quantum[axis] + center[axis];
        }
        Some(transform.apply(point))
    };
    for i in 0..polygons {
        if output.len() > MAX_TRIANGLES {
            return None;
        }
        let polygon: [u8; 16] = bytes(data, polygon_data + 16 * i)?;
        let index = |at: usize| u16::from_le_bytes([polygon[at], polygon[at + 1]]);
        let kind = polygon[0] & 7;
        if kind != 0 && kind != 3 {
            continue;
        }
        let (material, flags) = match (materials, material_ids) {
            (Some(materials), Some(ids)) => {
                let [id] = bytes(data, ids + i)?;
                if id >= material_count.max(1) {
                    return None;
                }
                let first = word(data, materials + 8 * usize::from(id))?;
                let second = word(data, materials + 8 * usize::from(id) + 4)?;
                (
                    first as u8,
                    (first >> 24) as u16 | ((second & 0xff) << 8) as u16,
                )
            }
            _ => (0, 0),
        };
        if kind == 0 {
            output.push((
                material,
                flags,
                [
                    vertex(index(4) & 0x7fff)?,
                    vertex(index(6) & 0x7fff)?,
                    vertex(index(8) & 0x7fff)?,
                ],
            ));
        } else {
            let corners = [
                vertex(index(4))?,
                vertex(index(6))?,
                vertex(index(8))?,
                vertex(index(10))?,
            ];
            diagonal_box(material, flags, corners, output);
        }
    }
    Some(())
}

fn diagonal_box(material: u8, flags: u16, corners: [Point; 4], output: &mut Vec<Triangle>) {
    let opposite = |corner: usize| -> Point {
        std::array::from_fn(|axis| {
            corners.iter().map(|point| point[axis]).sum::<f32>() * 0.5 - corners[corner][axis]
        })
    };
    for (a, b, c, d) in [
        (0, 1, 2, 3),
        (0, 2, 1, 3),
        (0, 3, 1, 2),
        (1, 2, 0, 3),
        (1, 3, 0, 2),
        (2, 3, 0, 1),
    ] {
        output.push((material, flags, [corners[a], opposite(c), corners[b]]));
        output.push((material, flags, [corners[a], corners[b], opposite(d)]));
    }
}

fn solid_box(
    material: u8,
    min: Point,
    max: Point,
    transform: Transform,
    output: &mut Vec<Triangle>,
) {
    let corners = [
        [min[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [max[0], min[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    diagonal_box(
        material,
        0,
        corners.map(|point| transform.apply(point)),
        output,
    );
}

struct MetaBlock {
    name: u32,
    start: usize,
    length: usize,
}

fn meta_blocks(data: &[u8]) -> Option<Vec<MetaBlock>> {
    let count = usize::from(half(data, 76)?);
    let Some(blocks) = pointer(data, 48)? else {
        return Some(Vec::new());
    };
    (0..count)
        .map(|i| {
            let block = blocks + 16 * i;
            let length = word(data, block + 4)? as usize;
            let start = pointer(data, block + 8)?.unwrap_or_default();
            data.get(start..start.checked_add(length)?)?;
            Some(MetaBlock {
                name: word(data, block)?,
                start,
                length,
            })
        })
        .collect()
}

fn structure_size(data: &[u8], name: u32) -> Option<usize> {
    let count = usize::from(half(data, 72)?);
    let structures = pointer(data, 32)??;
    (0..count).find_map(|i| {
        let structure = structures + 32 * i;
        (word(data, structure)? == name)
            .then(|| word(data, structure + 24))?
            .map(|size| size as usize)
    })
}

fn items<'a>(
    data: &'a [u8],
    blocks: &'a [MetaBlock],
    name: &str,
    size: usize,
) -> impl Iterator<Item = usize> + 'a {
    let name = rage_hash(name.bytes());
    let supported = structure_size(data, name).is_none_or(|actual| actual == size);
    blocks
        .iter()
        .filter(move |block| supported && block.name == name)
        .flat_map(move |block| (0..block.length / size).map(move |i| block.start + i * size))
}

fn entity(data: &[u8], offset: usize) -> Option<(u32, Entity)> {
    Some((
        word(data, offset + 8)?,
        Entity {
            position: vector(data, offset + 32)?,
            rotation: vector(data, offset + 48)?,
            scale: vector(data, offset + 64)?,
        },
    ))
}

pub(super) fn placements(data: &[u8]) -> Option<Vec<Placement>> {
    let blocks = meta_blocks(data)?;
    let map = items(data, &blocks, "CMapData", 512).next()?;
    let active = word(data, map + 16)? & SCRIPTED_MAP == 0;
    let mut placements = Vec::new();
    for (name, size, interior) in [("CEntityDef", 128, false), ("CMloInstanceDef", 160, true)] {
        for offset in items(data, &blocks, name, size) {
            let (archetype, entity) = entity(data, offset)?;
            placements.push(Placement {
                archetype,
                entity,
                interior,
                active,
            });
        }
    }
    Some(placements)
}

pub(super) fn archetypes(data: &[u8], output: &mut Archetypes) -> Option<()> {
    let blocks = meta_blocks(data)?;
    for (name, size) in [("CBaseArchetypeDef", 144), ("CTimeArchetypeDef", 160)] {
        for offset in items(data, &blocks, name, size) {
            let flags = word(data, offset + 12)?;
            if flags & DOOR_ARCHETYPE == 0 {
                output.movable.insert(
                    word(data, offset + 88)?,
                    flags & OBJECT_ARCHETYPE != 0 && flags & FIXED_ARCHETYPE == 0,
                );
            }
        }
    }
    for offset in items(data, &blocks, "CMloArchetypeDef", 240) {
        let count = usize::from(half(data, offset + 160)?);
        let resolve = |at: usize| -> Option<usize> {
            let pointer = word(data, at)?;
            let block = blocks.get((pointer & 0xfff).checked_sub(1)? as usize)?;
            let offset = (pointer >> 12) as usize;
            (offset < block.length).then_some(block.start + offset)
        };
        let mut children = Vec::with_capacity(count);
        if count != 0 {
            let pointers = resolve(offset + 152)?;
            for i in 0..count {
                children.push(entity(data, resolve(pointers + 8 * i)?)?);
            }
        }
        output.interiors.insert(word(data, offset + 88)?, children);
    }
    Some(())
}
