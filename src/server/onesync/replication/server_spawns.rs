use super::{BitOutput, GTA_NODES, NodeData, ServerSpawn, SpawnKind, SyncTree, entity_schema};

const MISSION_POPULATION_TYPE: usize = 7;

impl SyncTree {
    pub(super) fn server_spawn(spawn: &ServerSpawn, timestamp: u32, extended_ids: bool) -> Self {
        let mut nodes = [const { None }; GTA_NODES];
        let [x, y, z, heading] = spawn.transform;
        let (sector_x, offset_x) = sector_axis(x, 512.0, 54.0);
        let (sector_y, offset_y) = sector_axis(y, 512.0, 54.0);
        let (sector_z, offset_z) = sector_axis(z + 1700.0, 0.0, 69.0);
        let ped = matches!(spawn.kind, SpawnKind::Ped);
        let sector_node = if ped { 27 } else { 16 };
        nodes[sector_node] = Some(node(&[(10, sector_x), (10, sector_y), (6, sector_z)]));

        let orientation = heading_components(heading);
        if let SpawnKind::Object { dynamic } = spawn.kind {
            nodes[0] = Some(node(&[
                (5, 4),
                (32, spawn.model as usize),
                (1, usize::from(dynamic)),
                (6, 0),
            ]));
            nodes[2] = Some(node(&[(8, 4), (5, 0)]));
            nodes[17] = Some(node(&[
                (1, 1),
                (20, offset(offset_x, 20)),
                (20, offset(offset_y, 20)),
                (20, offset(offset_z, 20)),
            ]));
            nodes[18] = Some(node(&[
                (1, 0),
                orientation[0],
                orientation[1],
                orientation[2],
                orientation[3],
            ]));
        } else if ped {
            nodes[0] = Some(node(&[
                (2, 0),
                (4, MISSION_POPULATION_TYPE),
                (32, spawn.model as usize),
                (16, usize::from(spawn.random_seed)),
                (1, 0),
                (32, 0x87bf_f09a),
                (3, 0b010),
                (super::codec::id_width(extended_ids), 200),
                (1, 0),
            ]));
            let heading = (heading / 360.0 * 127.0).clamp(-127.0, 127.0) as i32;
            let sign = usize::from(heading < 0);
            let magnitude = heading.unsigned_abs() as usize;
            nodes[16] = Some(node(&[
                (1, sign),
                (7, magnitude),
                (1, sign),
                (7, magnitude),
            ]));
            nodes[28] = Some(node(&[
                (12, offset(offset_x, 12)),
                (12, offset(offset_y, 12)),
                (12, offset(offset_z, 12)),
                (1, 0),
            ]));
        } else {
            nodes[0] = Some(node(&[
                (32, spawn.model as usize),
                (4, MISSION_POPULATION_TYPE),
                (16, usize::from(spawn.random_seed)),
                (1, 0),
                (19, 1000),
                (3, 2),
                (32, timestamp as usize),
                (3, 0),
            ]));
            if matches!(
                spawn.kind,
                SpawnKind::Automobile | SpawnKind::Helicopter | SpawnKind::Trailer
            ) {
                nodes[1] = Some(node(&[(1, 1)]));
            }
            nodes[17] = Some(node(&[
                (12, offset(offset_x, 12)),
                (12, offset(offset_y, 12)),
                (12, offset(offset_z, 12)),
            ]));
            nodes[18] = Some(node(&orientation));
        }

        if spawn.resource != 0 {
            let script_info_node = if ped { 10 } else { 9 };
            nodes[script_info_node] = Some(node(&[
                (1, 1),
                (32, spawn.resource as usize),
                (32, timestamp as usize),
                (2, 0),
                (32, 12),
                (4, 0),
            ]));
        }

        Self {
            nodes: nodes.into(),
            extended_ids,
            ..Self::empty(
                entity_schema(spawn.kind.wire_type(), false).expect("server spawn schema"),
            )
        }
    }
}

pub(in crate::server::onesync) fn spawn_rotation(heading: f32) -> [f32; 3] {
    let orientation = node(&heading_components(heading));
    super::entity_data::decode_rotation(orientation.reader()).expect("complete spawn orientation")
}

fn heading_components(heading: f32) -> [(usize, usize); 4] {
    let (sine, cosine) = f64::from(heading.to_radians() * 0.5).sin_cos();
    let (largest, remaining) = if cosine.abs() > sine.abs() {
        (3, sine.copysign(sine * cosine))
    } else {
        (2, cosine.copysign(sine * cosine))
    };
    let remaining = remaining as f32;
    let half_range = 1.0 / f32::from_bits(0x3fb5_04f7);
    let component = ((remaining + half_range) / (2.0 * half_range) * 2047.0).round() as usize;
    let component = if remaining == 0.0 { 1023 } else { component };
    [(2, largest), (11, 1023), (11, 1023), (11, component)]
}

pub(super) fn sector_axis(value: f32, origin: f32, width: f32) -> (usize, f32) {
    let index = (f64::from(value) / f64::from(width) + f64::from(origin)) as usize;
    let relative = value - (index as f32 - origin) * width;
    (index, relative / width)
}

pub(super) fn offset(ratio: f32, resolution: usize) -> usize {
    (ratio * ((1 << resolution) - 1) as f32) as usize
}

pub(super) fn node(fields: &[(usize, usize)]) -> NodeData {
    let mut bits = BitOutput::default();
    for &(width, value) in fields {
        bits.write(width, value);
    }
    NodeData {
        bits: bits.bytes,
        len: bits.offset,
    }
}
