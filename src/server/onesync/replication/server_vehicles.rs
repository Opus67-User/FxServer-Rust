use super::{AUTOMOBILE_TREE, BIKE_TREE, BitOutput, NODE_COUNT, NodeData, ServerVehicle, SyncTree};

const MISSION_POPULATION_TYPE: usize = 7;

impl SyncTree {
    pub(super) fn server_vehicle(vehicle: &ServerVehicle, timestamp: u32) -> Self {
        let automobile = vehicle.entity_type == 0;
        let mut nodes = [const { None }; NODE_COUNT];
        nodes[0] = Some(node(&[
            (32, vehicle.model as usize),
            (4, MISSION_POPULATION_TYPE),
            (16, usize::from(vehicle.random_seed)),
            (1, 0),
            (19, 1000),
            (3, 2),
            (32, timestamp as usize),
            (3, 0),
        ]));
        if automobile {
            nodes[1] = Some(node(&[(1, 1)]));
        }
        let [x, y, z, heading] = vehicle.transform;
        let (sector_x, offset_x) = sector_axis(x, 512.0, 54.0);
        let (sector_y, offset_y) = sector_axis(y, 512.0, 54.0);
        let (sector_z, offset_z) = sector_axis(z + 1700.0, 0.0, 69.0);
        nodes[16] = Some(node(&[(10, sector_x), (10, sector_y), (6, sector_z)]));
        nodes[17] = Some(node(&[(12, offset_x), (12, offset_y), (12, offset_z)]));
        let (sine, cosine) = (heading.to_radians() * 0.5).sin_cos();
        let (largest, remaining) = if cosine.abs() > sine.abs() {
            (3, sine.copysign(sine * cosine))
        } else {
            (2, cosine.copysign(sine * cosine))
        };
        let half_range = std::f32::consts::FRAC_1_SQRT_2;
        let component = ((remaining + half_range) / (2.0 * half_range) * 2047.0).round() as usize;
        nodes[18] = Some(node(&[
            (2, largest),
            (11, 1024),
            (11, 1024),
            (11, component),
        ]));
        if vehicle.resource != 0 {
            nodes[9] = Some(node(&[
                (1, 1),
                (32, vehicle.resource as usize),
                (32, timestamp as usize),
                (2, 0),
                (32, 12),
                (4, 0),
            ]));
        }

        Self {
            schema: if automobile {
                &AUTOMOBILE_TREE
            } else {
                &BIKE_TREE
            },
            nodes,
        }
    }
}

fn sector_axis(value: f32, origin: f32, width: f32) -> (usize, usize) {
    let index = (value / width + origin) as usize;
    let offset = value - (index as f32 - origin) * width;
    (index, ((offset / width) * 4095.0) as usize)
}

fn node(fields: &[(usize, usize)]) -> NodeData {
    let mut bits = BitOutput::default();
    for &(width, value) in fields {
        bits.write(width, value);
    }
    NodeData {
        bits: bits.bytes,
        len: bits.offset,
    }
}
