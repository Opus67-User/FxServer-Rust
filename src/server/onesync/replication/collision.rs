mod maps;
mod pack;
mod storage;
#[cfg(test)]
mod tests;
mod tree;

use std::{cell::RefCell, collections::HashMap, path::Path};

use anyhow::Result;

pub(super) use maps::MapCollision;
pub(crate) use pack::pack_fog_of_war;
use storage::{Block, Storage};
use tree::{Bounds, Tree};

const MAX_CACHED_TRIANGLES: usize = 1_572_864;
const MAX_ANSWERS: usize = 16_384;
const RECENT_BLOCKERS: usize = 4;
const MISSING: u16 = u16::MAX;

type Point = [f32; 3];
type Triangle = [Point; 3];

pub(super) struct CollisionMap {
    blocks: Vec<Block>,
    tree: Tree,
    cache: RefCell<Cache>,
    layer: Option<Box<CollisionMap>>,
}

type Sightline = ([[u32; 3]; 2], Option<u32>);

struct Cache {
    source: Storage,
    pages: Vec<Page>,
    slots: Vec<u16>,
    capacity: usize,
    hand: usize,
    answers: HashMap<Sightline, bool>,
    recent_blockers: Vec<Triangle>,
    reported_error: bool,
}

struct Page {
    key: usize,
    used: bool,
    triangles: Vec<Triangle>,
    tree: Tree,
}

#[derive(Clone, Copy)]
struct Ray {
    origin: Point,
    direction: Point,
    inverse: Point,
}

impl Ray {
    fn new(origin: Point, direction: Point) -> Self {
        Self {
            origin,
            direction,
            inverse: direction.map(f32::recip),
        }
    }
}

impl CollisionMap {
    pub(super) fn load(root: &Path) -> Result<Self> {
        let map = Self::open(root)?;
        let opaque_count: usize = map.blocks.iter().map(|b| usize::from(b.triangles)).sum();
        if crate::console::styled() {
            crate::console::line(
                "fog of war",
                format_args!(
                    "^2Ready^7   /   {:.2}M triangles   /   {} blocks",
                    opaque_count as f64 / 1_000_000.0,
                    map.blocks.len()
                ),
                false,
            );
        } else {
            crate::console::info!(
                "Fog of war indexed {opaque_count} opaque triangles from {} surfaces in {} blocks",
                map.cache.borrow().source.surfaces,
                map.blocks.len()
            );
        }
        Ok(map)
    }

    fn open(root: &Path) -> Result<Self> {
        let (source, mut blocks) = Storage::open(root)?;
        let tree = Tree::index(&mut blocks);
        let slots = vec![MISSING; blocks.len()];
        Ok(Self {
            blocks,
            tree,
            cache: RefCell::new(Cache {
                capacity: MAX_CACHED_TRIANGLES / source.block_size(),
                source,
                pages: Vec::new(),
                slots,
                hand: 0,
                answers: HashMap::new(),
                recent_blockers: Vec::new(),
                reported_error: false,
            }),
            layer: None,
        })
    }

    pub(super) fn set_layer(&mut self, layer: Option<Self>) {
        let cache = self.cache.get_mut();
        cache.answers.clear();
        cache.recent_blockers.clear();
        self.layer = layer.map(Box::new);
    }

    pub(super) fn clear_cache(&mut self) {
        if let Some(layer) = &mut self.layer {
            layer.clear_cache();
        }
        let cache = self.cache.get_mut();
        cache.pages = Vec::new();
        cache.slots.fill(MISSING);
        cache.hand = 0;
        cache.answers = HashMap::new();
        cache.recent_blockers.clear();
    }

    #[cfg(test)]
    pub(super) fn visible(&self, [x, y, z]: Point, target: Point) -> bool {
        self.visible_from([x, y, z + 0.65], target)
    }

    pub(super) fn clear_segment(&self, from: Point, to: Point) -> bool {
        let mut cache = self.cache.borrow_mut();
        match self.blocker(Ray::new(from, subtract(to, from)), &mut cache) {
            Ok(hit) => hit.is_none(),
            Err(error) => cache.read_failure(error),
        }
    }

    #[cfg(test)]
    pub(super) fn visible_from(&self, observer: Point, target: Point) -> bool {
        self.target_visible(observer, target, None)
    }

    pub(super) fn target_visible(
        &self,
        observer: Point,
        target: Point,
        car_heading: Option<f32>,
    ) -> bool {
        if self.blocks.is_empty() && self.layer.is_none() {
            return true;
        }
        let mut cache = self.cache.borrow_mut();
        let heading = car_heading.filter(|h| h.is_finite());
        let key = (
            [observer, target].map(|p| p.map(f32::to_bits)),
            heading.map(f32::to_bits),
        );
        if let Some(&answer) = cache.answers.get(&key) {
            return answer;
        }
        match self.trace(observer, target, heading, &mut cache) {
            Ok(answer) => {
                if cache.answers.len() == MAX_ANSWERS {
                    cache.answers.clear();
                }
                cache.answers.insert(key, answer);
                answer
            }
            Err(error) => cache.read_failure(error),
        }
    }

    fn trace(
        &self,
        eye: Point,
        target: Point,
        heading: Option<f32>,
        cache: &mut Cache,
    ) -> Result<bool> {
        let [x, y, z] = target;
        let [ox, oy, _] = eye;
        let [dx, dy] = [x - ox, y - oy];
        let scale = 0.30 / (dx * dx + dy * dy).sqrt().max(0.01);
        for sample in [
            [x, y, z + 0.75],
            [x, y, z + 0.15],
            [x + dy * scale, y - dx * scale, z + 0.40],
            [x - dy * scale, y + dx * scale, z + 0.40],
            [x, y, z - 0.75],
        ] {
            if self.sample_clear(eye, sample, cache)? {
                return Ok(true);
            }
        }
        if let Some(yaw) = heading {
            let (sin, cos) = yaw.to_radians().sin_cos();
            let center = [x, y, z + 0.1];
            for length in [-1.8, 1.8] {
                for width in [-0.8, 0.8] {
                    let corner = [
                        x + width * cos - length * sin,
                        y + width * sin + length * cos,
                        center[2],
                    ];
                    if self.sample_clear(eye, corner, cache)?
                        && self
                            .blocker(Ray::new(center, subtract(corner, center)), cache)?
                            .is_none()
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn sample_clear(&self, eye: Point, sample: Point, cache: &mut Cache) -> Result<bool> {
        let direction = subtract(sample, eye);
        if cache
            .recent_blockers
            .iter()
            .any(|t| crosses(eye, direction, t))
        {
            return Ok(false);
        }
        let Some(blocker) = self.blocker(Ray::new(eye, direction), cache)? else {
            return Ok(true);
        };
        if cache.recent_blockers.len() == RECENT_BLOCKERS {
            cache.recent_blockers.pop();
        }
        cache.recent_blockers.insert(0, blocker);
        Ok(false)
    }

    fn blocker(&self, ray: Ray, cache: &mut Cache) -> Result<Option<Triangle>> {
        let hit = self.nearest_block(ray, cache)?;
        match &self.layer {
            Some(layer) if hit.is_none() => layer.blocker(ray, &mut layer.cache.borrow_mut()),
            _ => Ok(hit),
        }
    }

    fn nearest_block(&self, ray: Ray, cache: &mut Cache) -> Result<Option<Triangle>> {
        for range in self.tree.intersections(ray) {
            for key in range {
                let block = &self.blocks[key];
                if !block.bounds.intersects(ray) {
                    continue;
                }
                let page = cache.page(key, block)?;
                for leaf in page.tree.intersections(ray) {
                    if let Some(t) = page.triangles[leaf]
                        .iter()
                        .find(|t| crosses(ray.origin, ray.direction, t))
                    {
                        return Ok(Some(*t));
                    }
                }
            }
        }
        Ok(None)
    }
}

impl Cache {
    fn read_failure(&mut self, error: anyhow::Error) -> bool {
        if !self.reported_error {
            crate::console::error!("Fog of war could not read collision data: {error:#}");
            self.reported_error = true;
        }
        false
    }

    fn page(&mut self, key: usize, block: &Block) -> Result<&Page> {
        let index = match self.slots[key] {
            MISSING => self.load(key, block)?,
            slot => usize::from(slot),
        };
        let page = &mut self.pages[index];
        page.used = true;
        Ok(page)
    }

    fn load(&mut self, key: usize, block: &Block) -> Result<usize> {
        self.source.read(block)?;
        let index = if self.pages.len() < self.capacity {
            self.pages.push(Page {
                key,
                used: false,
                triangles: Vec::with_capacity(self.source.block_size()),
                tree: Tree::default(),
            });
            self.pages.len() - 1
        } else {
            loop {
                let index = self.hand;
                self.hand = (index + 1) % self.pages.len();
                let page = &mut self.pages[index];
                if !std::mem::take(&mut page.used) {
                    self.slots[page.key] = MISSING;
                    break index;
                }
            }
        };
        self.slots[key] = index as u16;
        let page = &mut self.pages[index];
        page.key = key;
        std::mem::swap(&mut page.triangles, &mut self.source.triangles);
        page.tree.rebuild(&page.triangles);
        Ok(index)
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
