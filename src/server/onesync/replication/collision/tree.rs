use super::{Point, Ray, Triangle, maps::Transform};
use std::ops::Range;

pub(super) const LEAF_SIZE: usize = 8;
const BLOCK_LEAF: usize = 4;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Bounds {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    pub(super) fn around(triangles: &[Triangle]) -> Self {
        let mut bounds = Self::empty();
        for &p in triangles.iter().flatten() {
            bounds.extend(p);
        }
        bounds
    }

    fn extend(&mut self, point: Point) {
        for (axis, value) in point.into_iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }

    pub(super) fn transformed(self, transform: Transform) -> Self {
        let mut bounds = Self::empty();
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

    pub(super) fn longest_axis(self) -> usize {
        let extent = |axis: usize| self.max[axis] - self.min[axis];
        (0..3)
            .max_by(|&a, &b| extent(a).total_cmp(&extent(b)))
            .unwrap()
    }

    pub(super) fn intersects(&self, ray: Ray) -> bool {
        let (mut near, mut far) = (0., 1.);
        for axis in 0..3 {
            if ray.inverse[axis].is_infinite() {
                if ray.origin[axis] < self.min[axis] || ray.origin[axis] > self.max[axis] {
                    return false;
                }
                continue;
            }
            let a = (self.min[axis] - ray.origin[axis]) * ray.inverse[axis];
            let b = (self.max[axis] - ray.origin[axis]) * ray.inverse[axis];
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            if lo > near {
                near = lo;
            }
            if hi < far {
                far = hi;
            }
            if far < near {
                return false;
            }
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Tree {
    nodes: Vec<Node>,
}

struct Node {
    bounds: Bounds,
    items_end: u32,
    subtree_end: u32,
}

impl Tree {
    pub(super) fn index<T>(items: &mut [T], bounds: fn(&T) -> Bounds) -> Self {
        let mut tree = Self::default();
        if !items.is_empty() {
            tree.reserve(items.len(), BLOCK_LEAF);
            tree.index_range(items, bounds, 0);
        }
        tree
    }

    pub(super) fn rebuild(&mut self, triangles: &[Triangle]) {
        self.nodes.clear();
        self.reserve(triangles.len(), LEAF_SIZE);
        self.triangle_range(triangles, 0);
    }

    fn reserve(&mut self, items: usize, leaf: usize) {
        let leaves = items.div_ceil(leaf).next_power_of_two();
        self.nodes.reserve_exact(2 * leaves - 1);
    }

    fn begin(&mut self, end: usize) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            bounds: Bounds::empty(),
            items_end: end as u32,
            subtree_end: 0,
        });
        index
    }

    fn finish(&mut self, index: usize, bounds: Bounds) {
        self.nodes[index].bounds = bounds;
        self.nodes[index].subtree_end = self.nodes.len() as u32;
    }

    fn index_range<T>(&mut self, items: &mut [T], bounds_of: fn(&T) -> Bounds, start: usize) {
        let index = self.begin(start + items.len());
        let mut bounds = Bounds::empty();
        for item in items.iter().map(bounds_of) {
            bounds.extend(item.min);
            bounds.extend(item.max);
        }
        if items.len() > BLOCK_LEAF {
            let axis = bounds.longest_axis();
            let center = |item: &T| {
                let bounds = bounds_of(item);
                bounds.min[axis] + bounds.max[axis]
            };
            let middle = items.len() / 2;
            items.select_nth_unstable_by(middle, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = items.split_at_mut(middle);
            self.index_range(left, bounds_of, start);
            self.index_range(right, bounds_of, start + middle);
        }
        self.finish(index, bounds);
    }

    fn triangle_range(&mut self, triangles: &[Triangle], start: usize) -> Bounds {
        let index = self.begin(start + triangles.len());
        let bounds = if triangles.len() > LEAF_SIZE {
            let (left, right) = triangles.split_at(triangles.len() / 2);
            let mut first = self.triangle_range(left, start);
            let second = self.triangle_range(right, start + left.len());
            first.extend(second.min);
            first.extend(second.max);
            first
        } else {
            Bounds::around(triangles)
        };
        self.finish(index, bounds);
        bounds
    }

    pub(super) fn intersections(&self, ray: Ray) -> impl Iterator<Item = Range<usize>> {
        let mut index = 0;
        let mut start = 0;
        std::iter::from_fn(move || {
            while let Some(node) = self.nodes.get(index) {
                let end = node.items_end as usize;
                if !node.bounds.intersects(ray) {
                    index = node.subtree_end as usize;
                    start = end;
                    continue;
                }
                index += 1;
                if index == node.subtree_end as usize {
                    return Some(std::mem::replace(&mut start, end)..end);
                }
            }
            None
        })
    }
}
