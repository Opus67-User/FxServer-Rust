use std::{
    fs,
    io::{BufReader, Read},
    path::Path,
};

use anyhow::{Context, Result, ensure};

const MAGIC: &[u8; 8] = b"FXLOS001";
const MAX_TRIANGLES: usize = 100_000_000;
const RECORD_BYTES: usize = 40;
const LEAF_SIZE: usize = 8;
const SEE_THROUGH: u16 = 1 << 2;

type Point = [f32; 3];
type Triangle = [Point; 3];

pub(super) struct CollisionMap {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

struct Node {
    min: Point,
    max: Point,
    triangles_end: u32,
    subtree_end: u32,
}

fn opaque(material: u8, flags: u16) -> bool {
    flags & SEE_THROUGH == 0
        && matches!(
            material,
            0..=45 | 47..=49 | 53..=60 | 63 | 66..=79 | 81..=88 | 92..=110 | 114
                | 116..=118 | 124 | 132..=134 | 145 | 174..=175 | 177..=179 | 181..=182
        )
}

impl CollisionMap {
    pub(super) fn load(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let path = root.join("fog-of-war.bin");
        ensure!(
            path.symlink_metadata()?.is_file() && path.canonicalize()? == path,
            "expected a regular fog-of-war.bin in the server root"
        );
        let file = fs::File::open(path)?;
        let length = file.metadata()?.len();
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut header = [0; 12];
        reader.read_exact(&mut header)?;
        ensure!(header.starts_with(MAGIC), "unrecognized collision format");
        let count = u32::from_le_bytes(header[8..].try_into().unwrap()) as usize;
        ensure!(
            (1..=MAX_TRIANGLES).contains(&count)
                && length == (header.len() + count * RECORD_BYTES) as u64,
            "invalid collision triangle count or file length"
        );
        let mut triangles = Vec::new();
        triangles
            .try_reserve_exact(count)
            .context("collision map too large")?;
        let mut record = [0; RECORD_BYTES];
        for index in 0..count {
            reader.read_exact(&mut record)?;
            ensure!(record[1] == 0, "invalid collision record {index}");
            let mut triangle = [[0.0; 3]; 3];
            let (coordinates, _) = record[4..].as_chunks::<4>();
            for (coordinate, &bytes) in triangle.iter_mut().flatten().zip(coordinates) {
                *coordinate = f32::from_le_bytes(bytes);
                ensure!(
                    coordinate.abs() <= 100_000.0,
                    "invalid coordinate in triangle {index}"
                );
            }
            if opaque(record[0], u16::from_le_bytes([record[2], record[3]])) {
                triangles.push(triangle);
            }
        }
        let mut nodes = Vec::new();
        if !triangles.is_empty() {
            let leaves = triangles.len().div_ceil(LEAF_SIZE).next_power_of_two();
            nodes
                .try_reserve_exact(2 * leaves - 1)
                .context("collision index too large")?;
            Self::build(&mut nodes, &mut triangles, 0);
        }
        crate::console::info!(
            "Fog of war loaded {} opaque triangles from {count} surfaces",
            triangles.len()
        );
        Ok(Self { triangles, nodes })
    }

    fn build(nodes: &mut Vec<Node>, triangles: &mut [Triangle], start: usize) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for point in triangles.iter().flatten() {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        let index = nodes.len();
        nodes.push(Node {
            min,
            max,
            triangles_end: (start + triangles.len()) as u32,
            subtree_end: 0,
        });
        if triangles.len() > LEAF_SIZE {
            let axis = (0..3)
                .max_by(|&a, &b| (max[a] - min[a]).total_cmp(&(max[b] - min[b])))
                .unwrap();
            let center = |[a, b, c]: &Triangle| a[axis] + b[axis] + c[axis];
            let middle = triangles.len() / 2;
            triangles.select_nth_unstable_by(middle, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = triangles.split_at_mut(middle);
            Self::build(nodes, left, start);
            Self::build(nodes, right, start + middle);
        }
        nodes[index].subtree_end = nodes.len() as u32;
    }

    fn blocked(&self, origin: Point, target: Point) -> bool {
        let direction = subtract(target, origin);
        let inverse = direction.map(f32::recip);
        let mut index = 0;
        let mut start = 0;
        while let Some(node) = self.nodes.get(index) {
            let end = node.triangles_end as usize;
            if !node.intersects(origin, inverse) {
                index = node.subtree_end as usize;
                start = end;
                continue;
            }
            index += 1;
            if index == node.subtree_end as usize {
                if self.triangles[start..end]
                    .iter()
                    .any(|t| crosses(origin, direction, t))
                {
                    return true;
                }
                start = end;
            }
        }
        false
    }

    pub(super) fn visible(&self, observer: Point, target: Point) -> bool {
        let [x, y, z] = target;
        let [ox, oy, oz] = observer;
        let eye = [ox, oy, oz + 0.65];
        let [dx, dy] = [x - ox, y - oy];
        let scale = 0.30 / (dx * dx + dy * dy).sqrt().max(0.01);
        [
            [x, y, z + 0.75],
            [x, y, z + 0.15],
            [x + dy * scale, y - dx * scale, z + 0.40],
            [x - dy * scale, y + dx * scale, z + 0.40],
            [x, y, z - 0.75],
        ]
        .into_iter()
        .any(|sample| !self.blocked(eye, sample))
    }
}

impl Node {
    fn intersects(&self, origin: Point, inverse: Point) -> bool {
        let (mut near, mut far) = (0.0_f32, 1.0_f32);
        for axis in 0..3 {
            if inverse[axis].is_infinite() {
                if origin[axis] < self.min[axis] || origin[axis] > self.max[axis] {
                    return false;
                }
                continue;
            }
            let a = (self.min[axis] - origin[axis]) * inverse[axis];
            let b = (self.max[axis] - origin[axis]) * inverse[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if far < near {
                return false;
            }
        }
        true
    }
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross([a, b, c]: Point, [x, y, z]: Point) -> Point {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn dot([a, b, c]: Point, [x, y, z]: Point) -> f32 {
    a * x + b * y + c * z
}

fn crosses(origin: Point, direction: Point, &[a, b, c]: &Triangle) -> bool {
    let ab = subtract(b, a);
    let ac = subtract(c, a);
    let normal = cross(direction, ac);
    let det = dot(ab, normal);
    if det.abs() < 1e-7 {
        return false;
    }
    let offset = subtract(origin, a);
    let u = dot(offset, normal) / det;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(offset, ab);
    let v = dot(direction, q) / det;
    let t = dot(ac, q) / det;
    v >= 0.0 && u + v <= 1.0 && t > 0.0 && t < 1.0
}
