use std::ops::Range;

use super::{Point, Ray, maps::Transform};

pub(super) const LANES: usize = 8;
const BINS: usize = 16;
const MAX_PENDING: usize = 128;
const EDGE: f32 = 1. / 512.;

type Lanes = [f32; LANES];

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Bounds {
    pub(super) const EMPTY: Self = Self {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    pub(super) fn around<'a>(points: impl IntoIterator<Item = &'a Point>) -> Self {
        let mut bounds = Self::EMPTY;
        for &point in points {
            bounds.extend(point);
        }
        bounds
    }

    fn extend(&mut self, point: Point) {
        for (axis, value) in point.into_iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }

    pub(super) fn join(mut self, other: Self) -> Self {
        self.extend(other.min);
        self.extend(other.max);
        self
    }

    pub(super) fn transformed(self, transform: Transform) -> Self {
        let mut bounds = Self::EMPTY;
        for corner in 0..8 {
            bounds.extend(transform.apply(std::array::from_fn(|axis| {
                if corner >> axis & 1 == 0 {
                    self.min[axis]
                } else {
                    self.max[axis]
                }
            })));
        }
        bounds
    }

    pub(super) fn shares_space(self, other: Self) -> bool {
        self.holds_center(other) || other.holds_center(self)
    }

    fn holds_center(self, other: Self) -> bool {
        let center = other.center();
        (0..3).all(|axis| (2. * self.min[axis]..=2. * self.max[axis]).contains(&center[axis]))
    }

    pub(super) fn half_area(self) -> f32 {
        let [x, y, z] = std::array::from_fn(|axis| (self.max[axis] - self.min[axis]).max(0.));
        x * y + y * z + z * x
    }

    fn center(self) -> Point {
        std::array::from_fn(|axis| self.min[axis] + self.max[axis])
    }
}

#[derive(Default)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    root: u32,
}

struct Node {
    min: [Lanes; 3],
    max: [Lanes; 3],
    child: [u32; LANES],
    used: u8,
    inner: u8,
}

struct Split {
    axis: usize,
    low: f32,
    scale: f32,
    bin: usize,
    below: Bounds,
    above: Bounds,
}

impl Split {
    fn bin(&self, bounds: Bounds) -> usize {
        (((bounds.center()[self.axis] - self.low) * self.scale) as usize).min(BINS - 1)
    }
}

impl Node {
    const EMPTY: Self = Self {
        min: [[0.; LANES]; 3],
        max: [[0.; LANES]; 3],
        child: [0; LANES],
        used: 0,
        inner: 0,
    };

    fn set(&mut self, lane: usize, bounds: Bounds, child: usize, inner: bool) {
        for axis in 0..3 {
            self.min[axis][lane] = bounds.min[axis] - EDGE;
            self.max[axis][lane] = bounds.max[axis] + EDGE;
        }
        self.child[lane] = child as u32;
        self.used |= 1 << lane;
        self.inner |= u8::from(inner) << lane;
    }

    fn intersected(&self, ray: Ray) -> u8 {
        let mut near = [0.; LANES];
        let mut far = [1.; LANES];
        for axis in 0..3 {
            let (origin, inverse) = (ray.origin[axis], ray.inverse[axis]);
            for lane in 0..LANES {
                let a = (self.min[axis][lane] - origin) * inverse;
                let b = (self.max[axis][lane] - origin) * inverse;
                let (low, high) = if a < b { (a, b) } else { (b, a) };
                near[lane] = if low > near[lane] { low } else { near[lane] };
                far[lane] = if high < far[lane] { high } else { far[lane] };
            }
        }
        lane_mask(std::array::from_fn(|lane| near[lane] <= far[lane])) & self.used
    }
}

pub(super) fn lane_mask(lanes: [bool; LANES]) -> u8 {
    lanes
        .iter()
        .enumerate()
        .fold(0, |mask, (lane, &set)| mask | u8::from(set) << lane)
}

impl Tree {
    pub(super) fn index<T>(items: &mut [T], bounds: fn(&T) -> Bounds) -> Self {
        let mut tree = Self::default();
        if !items.is_empty() {
            let whole = items.iter().map(bounds).fold(Bounds::EMPTY, Bounds::join);
            tree.branch(items, bounds, 0, whole);
            tree.nodes.shrink_to_fit();
        }
        tree
    }

    fn branch<T>(
        &mut self,
        items: &mut [T],
        bounds_of: fn(&T) -> Bounds,
        start: usize,
        whole: Bounds,
    ) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node::EMPTY);
        let mut parts = vec![(0..items.len(), whole)];
        while parts.len() < LANES {
            let widest = parts
                .iter()
                .enumerate()
                .filter(|(_, (range, _))| range.len() > LANES)
                .max_by(|(_, (_, a)), (_, (_, b))| a.half_area().total_cmp(&b.half_area()));
            let Some((part, _)) = widest else {
                break;
            };
            let (Range { start, end }, _) = parts.swap_remove(part);
            let (middle, below, above) = split(&mut items[start..end], bounds_of);
            parts.push((start..start + middle, below));
            parts.push((start + middle..end, above));
        }
        parts.sort_unstable_by_key(|(range, _)| range.len());
        while let Some((range, _)) = parts.iter().find(|(range, _)| range.len() > 1).cloned()
            && parts.len() + range.len() <= LANES + 1
        {
            parts.retain(|(part, _)| *part != range);
            parts.extend(range.map(|item| (item..item + 1, bounds_of(&items[item]))));
        }
        for (lane, (range, bounds)) in parts.into_iter().enumerate() {
            let inner = range.len() > 1;
            let child = if inner {
                let from = start + range.start;
                self.branch(&mut items[range], bounds_of, from, bounds)
            } else {
                start + range.start
            };
            self.nodes[index].set(lane, bounds, child, inner);
        }
        index
    }

    pub(super) fn group(&mut self, items: impl Iterator<Item = Bounds>) {
        self.nodes.clear();
        let mut level: Vec<Bounds> = items.collect();
        let mut nodes = 0;
        let mut width = level.len();
        while width > 1 || nodes == 0 && width != 0 {
            width = width.div_ceil(LANES);
            nodes += width;
        }
        self.nodes.reserve_exact(nodes);
        let mut first = 0;
        let mut inner = false;
        while !level.is_empty() {
            let start = self.nodes.len();
            let mut parents = Vec::with_capacity(level.len().div_ceil(LANES));
            for (group, children) in level.chunks(LANES).enumerate() {
                let mut node = Node::EMPTY;
                for (lane, &bounds) in children.iter().enumerate() {
                    node.set(lane, bounds, first + group * LANES + lane, inner);
                }
                self.nodes.push(node);
                parents.push(children.iter().copied().fold(Bounds::EMPTY, Bounds::join));
            }
            if parents.len() == 1 {
                break;
            }
            (level, first, inner) = (parents, start, true);
        }
        self.root = self.nodes.len().saturating_sub(1) as u32;
    }

    pub(super) fn find<R>(&self, ray: Ray, mut visit: impl FnMut(usize) -> Option<R>) -> Option<R> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut pending = [0; MAX_PENDING];
        pending[0] = self.root;
        let mut count = 1;
        while count != 0 {
            count -= 1;
            let node = &self.nodes[pending[count] as usize];
            let hits = node.intersected(ray);
            let mut leaves = hits & !node.inner;
            while leaves != 0 {
                let found = visit(node.child[leaves.trailing_zeros() as usize] as usize);
                if found.is_some() {
                    return found;
                }
                leaves &= leaves - 1;
            }
            let mut inner = hits & node.inner;
            while inner != 0 {
                pending[count] = node.child[inner.trailing_zeros() as usize];
                count += 1;
                inner &= inner - 1;
            }
        }
        None
    }
}

fn split<T>(items: &mut [T], bounds_of: fn(&T) -> Bounds) -> (usize, Bounds, Bounds) {
    if let Some(split) = cheapest_split(items, bounds_of) {
        let mut middle = 0;
        for i in 0..items.len() {
            if split.bin(bounds_of(&items[i])) < split.bin {
                items.swap(i, middle);
                middle += 1;
            }
        }
        return (middle, split.below, split.above);
    }
    let middle = items.len() / 2;
    let (below, above) = items.split_at(middle);
    let join = |half: &[T]| half.iter().map(bounds_of).fold(Bounds::EMPTY, Bounds::join);
    (middle, join(below), join(above))
}

pub(super) fn cheapest_cut<T>(items: &[T], bounds_of: fn(&T) -> Bounds) -> Option<(usize, usize)> {
    let split = cheapest_split(items, bounds_of)?;
    let below = items
        .iter()
        .filter(|item| split.bin(bounds_of(item)) < split.bin)
        .count();
    Some((split.axis, below))
}

fn cheapest_split<T>(items: &[T], bounds_of: fn(&T) -> Bounds) -> Option<Split> {
    let centers = items.iter().fold(Bounds::EMPTY, |mut centers, item| {
        centers.extend(bounds_of(item).center());
        centers
    });
    let scale: Point = std::array::from_fn(|axis| {
        let extent = centers.max[axis] - centers.min[axis];
        if extent > 0. {
            BINS as f32 * 0.9999 / extent
        } else {
            0.
        }
    });
    let mut bins = [[(0, Bounds::EMPTY); BINS]; 3];
    for item in items {
        let bounds = bounds_of(item);
        let center = bounds.center();
        for (axis, bins) in bins.iter_mut().enumerate() {
            let bin = ((center[axis] - centers.min[axis]) * scale[axis]) as usize;
            let (count, total) = &mut bins[bin.min(BINS - 1)];
            *count += 1;
            *total = total.join(bounds);
        }
    }
    let mut lowest = f32::INFINITY;
    let mut best = None;
    for (axis, bins) in bins.iter().enumerate() {
        let mut below = [(0, Bounds::EMPTY); BINS];
        for bin in 1..BINS {
            let (count, bounds) = bins[bin - 1];
            below[bin] = (below[bin - 1].0 + count, below[bin - 1].1.join(bounds));
        }
        let mut above = (0, Bounds::EMPTY);
        for bin in (1..BINS).rev() {
            above = (above.0 + bins[bin].0, above.1.join(bins[bin].1));
            if above.0 == 0 || below[bin].0 == 0 {
                continue;
            }
            let cost = [below[bin], above]
                .map(|(count, bounds)| count as f32 * bounds.half_area())
                .iter()
                .sum();
            if cost < lowest {
                lowest = cost;
                best = Some(Split {
                    axis,
                    low: centers.min[axis],
                    scale: scale[axis],
                    bin,
                    below: below[bin].1,
                    above: above.1,
                });
            }
        }
    }
    best
}
