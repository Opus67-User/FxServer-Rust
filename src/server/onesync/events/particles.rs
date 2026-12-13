use super::{BitReader, signed_float, unsigned_float};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Effect {
    effect_hash: u32,
    asset_hash: u32,
    pos_x: i32,
    pos_y: i32,
    pos_z: i32,
    offset_x: i32,
    offset_y: i32,
    offset_z: i32,
    rot_x: f32,
    rot_y: f32,
    rot_z: f32,
    scale: f32,
    axis_bitset: u8,
    is_on_entity: bool,
    entity_net_id: u16,
    f109: bool,
    f92: i32,
    f110: bool,
    f105: u8,
    f106: u8,
    f107: u8,
    f111: bool,
    f100: Opacity,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Opacity {
    Absent(i32),
    Value(f32),
}

fn vector(bits: &mut BitReader<'_>) -> Option<[f32; 3]> {
    Some([
        signed_float(bits, 19, 27648.0)?,
        signed_float(bits, 19, 27648.0)?,
        bits.read(19)? as f32 * (4416.0 / 524287.0) - 1700.0,
    ])
}

impl Effect {
    pub(super) fn read(data: &[u8], width: usize) -> Option<Self> {
        let mut bits = BitReader::new(data);
        let effect_hash = bits.read(32)? as u32;
        let asset_hash = bits.read(32)? as u32;
        let coordinates = vector(&mut bits)?.map(|v| v as i32);
        let [rot_x, rot_y, rot_z] = vector(&mut bits)?.map(|v| f64::from(v).to_degrees() as f32);
        let scale = unsigned_float(&mut bits, 10, 10.0)?;
        let axis_bitset = bits.read(3)? as u8;
        let is_on_entity = bits.read(1)? != 0;
        let (position, offset, entity_net_id) = if is_on_entity {
            ([0; 3], coordinates, bits.read(width)? as u16)
        } else {
            (coordinates, [0; 3], 0)
        };
        let f109 = bits.read(1)? != 0;
        let f92 = if f109 { bits.read(32)? as i32 } else { -1 };
        let f110 = bits.read(1)? != 0;
        let [f105, f106, f107] = if f110 {
            [
                bits.read(8)? as u8,
                bits.read(8)? as u8,
                bits.read(8)? as u8,
            ]
        } else {
            [0; 3]
        };
        let f111 = bits.read(1)? != 0;
        let f100 = if f111 {
            Opacity::Value(unsigned_float(&mut bits, 8, 1.0)?)
        } else {
            Opacity::Absent(-1)
        };
        Some(Self {
            effect_hash,
            asset_hash,
            pos_x: position[0],
            pos_y: position[1],
            pos_z: position[2],
            offset_x: offset[0],
            offset_y: offset[1],
            offset_z: offset[2],
            rot_x,
            rot_y,
            rot_z,
            scale,
            axis_bitset,
            is_on_entity,
            entity_net_id,
            f109,
            f92,
            f110,
            f105,
            f106,
            f107,
            f111,
            f100,
        })
    }
}
