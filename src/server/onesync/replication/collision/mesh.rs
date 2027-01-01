use super::{
    Point, Ray, Triangle, dot,
    maps::Transform,
    subtract,
    tree::{Bounds, LANES, Tree, lane_mask},
};

type Vectors = [[f32; LANES]; 3];

#[derive(Clone, Copy, Default)]
pub(super) struct Face {
    corner: Point,
    ab: Point,
    ac: Point,
}

pub(super) struct Pack {
    corner: Vectors,
    ab: Vectors,
    ac: Vectors,
}

#[derive(Default)]
pub(super) struct Mesh {
    packs: Vec<Pack>,
    tree: Tree,
}

impl Face {
    fn new([a, b, c]: Triangle) -> Self {
        Self {
            corner: a,
            ab: subtract(b, a),
            ac: subtract(c, a),
        }
    }

    pub(super) fn crossing(&self, ray: Ray, depth: f32) -> [f32; 2] {
        let [ux, uy, uz] = self.ab;
        let [vx, vy, vz] = self.ac;
        let normal = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
        let slope = dot(normal, ray.direction);
        let place = dot(normal, subtract(self.corner, ray.origin)) / slope;
        let reach = depth * dot(normal, normal).sqrt() / slope.abs();
        [place - reach, place + reach]
    }

    pub(super) fn transformed(self, transform: Transform) -> Self {
        Self {
            corner: transform.apply(self.corner),
            ab: transform.rotate(self.ab),
            ac: transform.rotate(self.ac),
        }
    }
}

impl Default for Pack {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Pack {
    pub(super) const EMPTY: Self = Self {
        corner: [[0.; LANES]; 3],
        ab: [[0.; LANES]; 3],
        ac: [[0.; LANES]; 3],
    };

    pub(super) fn set(&mut self, lane: usize, face: Face) {
        for axis in 0..3 {
            self.corner[axis][lane] = face.corner[axis];
            self.ab[axis][lane] = face.ab[axis];
            self.ac[axis][lane] = face.ac[axis];
        }
    }

    fn face(&self, lane: usize) -> Face {
        let vector = |vectors: &Vectors| std::array::from_fn(|axis| vectors[axis][lane]);
        Face {
            corner: vector(&self.corner),
            ab: vector(&self.ab),
            ac: vector(&self.ac),
        }
    }

    pub(super) fn blocker(&self, ray: Ray) -> Option<Face> {
        let [dx, dy, dz] = ray.direction;
        let [ox, oy, oz] = ray.origin;
        let ([ax, ay, az], [bx, by, bz], [cx, cy, cz]) = (&self.corner, &self.ab, &self.ac);
        let mut hits = [false; LANES];
        for i in 0..LANES {
            let nx = dy * cz[i] - dz * cy[i];
            let ny = dz * cx[i] - dx * cz[i];
            let nz = dx * cy[i] - dy * cx[i];
            let det = bx[i] * nx + by[i] * ny + bz[i] * nz;
            let (x, y, z) = (ox - ax[i], oy - ay[i], oz - az[i]);
            let u = (x * nx + y * ny + z * nz) / det;
            let qx = y * bz[i] - z * by[i];
            let qy = z * bx[i] - x * bz[i];
            let qz = x * by[i] - y * bx[i];
            let v = (dx * qx + dy * qy + dz * qz) / det;
            let t = (cx[i] * qx + cy[i] * qy + cz[i] * qz) / det;
            hits[i] = (det.abs() >= 1e-7)
                & (0.0..=1.0).contains(&u)
                & (v >= 0.)
                & (u + v <= 1.)
                & (t > 0.)
                & (t < 1.);
        }
        let mask = lane_mask(hits);
        (mask != 0).then(|| self.face(mask.trailing_zeros() as usize))
    }
}

impl Mesh {
    pub(super) fn rebuild(&mut self, triangles: &[Triangle]) {
        self.packs.clear();
        self.packs.extend(triangles.chunks(LANES).map(|chunk| {
            let mut pack = Pack::EMPTY;
            for (lane, &triangle) in chunk.iter().enumerate() {
                pack.set(lane, Face::new(triangle));
            }
            pack
        }));
        self.tree.group(
            triangles
                .chunks(LANES)
                .map(|chunk| Bounds::around(chunk.as_flattened())),
        );
    }

    pub(super) fn packs(&self) -> usize {
        self.packs.len()
    }

    pub(super) fn blocker(&self, ray: Ray) -> Option<Face> {
        self.tree.find(ray, |pack| self.packs[pack].blocker(ray))
    }
}
