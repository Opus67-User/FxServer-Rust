mod maps;
mod mesh;
mod pack;
mod props;
mod storage;
#[cfg(test)]
mod tests;
mod tree;

use std::{cell::RefCell, collections::HashMap, path::Path};

use anyhow::Result;

pub(super) use maps::{MapCollision, MapLayers};
use mesh::{Face, Mesh, Pack};
pub(crate) use pack::pack_fog_of_war;
use props::Props;
use storage::{Block, Storage};
use tree::{Bounds, LANES, Tree};

const MAX_CACHED_TRIANGLES: usize = 1_572_864;
const MAX_ANSWERS: usize = 16_384;
const HINTS: usize = 8192;
const HINT_METERS: f32 = 2.;
const EDGE_DEPTH: f32 = 3.0;
const EDGE_ENTER: f32 = 1.2;
const EDGE_STAY: f32 = 1.6;
const PROP_MARGIN: f32 = 0.4;
const MISSING: u16 = u16::MAX;
const MIN_SLOPE: f32 = 1e-30;
const MAX_INVERSE: f32 = 1e30;

type Point = [f32; 3];
type Triangle = [Point; 3];

pub(super) struct CollisionMap {
    blocks: Vec<Block>,
    tree: Tree,
    cache: RefCell<Cache>,
    layer: Option<Box<CollisionMap>>,
    props: Option<Props>,
}

#[derive(PartialEq, Eq, Hash)]
enum Sightline {
    Player([[u32; 3]; 3], bool),
    Vehicle([[u32; 3]; 2], Option<u32>),
}

struct Cache {
    source: Storage,
    pages: Vec<Page>,
    slots: Vec<u16>,
    capacity: usize,
    hand: usize,
    answers: HashMap<Sightline, bool>,
    recent: Pack,
    oldest: usize,
    last_blocker: Face,
    hints: Vec<Face>,
    reported_error: bool,
}

struct Page {
    key: usize,
    used: bool,
    mesh: Mesh,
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
            inverse: direction.map(|d| {
                if d.abs() < MIN_SLOPE {
                    MAX_INVERSE
                } else {
                    d.recip()
                }
            }),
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
        let tree = Tree::index(&mut blocks, |block| block.bounds);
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
                recent: Pack::EMPTY,
                oldest: 0,
                last_blocker: Face::default(),
                hints: Vec::new(),
                reported_error: false,
            }),
            layer: None,
            props: None,
        })
    }

    pub(super) fn set_layers(&mut self, layers: MapLayers) {
        self.layer = layers.map.map(Box::new);
        self.props = layers.props;
        self.forget_answers();
    }

    pub(super) fn displace_prop(&mut self, object: u16, position: Point) {
        if self
            .props
            .as_mut()
            .is_some_and(|props| props.displace(object, position))
        {
            self.forget_answers();
        }
    }

    pub(super) fn restore_prop(&mut self, object: u16) {
        if self
            .props
            .as_mut()
            .is_some_and(|props| props.restore(object))
        {
            self.forget_answers();
        }
    }

    fn forget_answers(&mut self) {
        let cache = self.cache.get_mut();
        cache.answers.clear();
        cache.recent = Pack::EMPTY;
        cache.hints = Vec::new();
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
        cache.recent = Pack::EMPTY;
        cache.hints = Vec::new();
    }

    #[cfg(test)]
    pub(super) fn visible(&self, [x, y, z]: Point, target: Point) -> bool {
        self.visible_from([x, y, z + 0.65], target)
    }

    pub(super) fn clear_segment(&self, from: Point, to: Point) -> bool {
        let direction @ [dx, dy, _] = subtract(to, from);
        let mut cache = self.cache.borrow_mut();
        match self.map_blocker(Ray::new(from, direction), &mut cache) {
            Ok(None) => {}
            Ok(Some(_)) => return false,
            Err(error) => return cache.read_failure(error),
        }
        let Some(props) = &self.props else {
            return true;
        };
        let scale = PROP_MARGIN / dx.hypot(dy).max(0.01);
        [0., -scale, scale].into_iter().any(|side| {
            let start = [from[0] + dy * side, from[1] - dx * side, from[2]];
            props.blocker(Ray::new(start, direction)).is_none()
        })
    }

    #[cfg(test)]
    pub(super) fn visible_from(&self, observer: Point, target: Point) -> bool {
        self.player_visible(observer, observer, target, false)
    }

    pub(super) fn player_visible(
        &self,
        camera: Point,
        eye: Point,
        target: Point,
        known: bool,
    ) -> bool {
        let key = Sightline::Player([camera, eye, target].map(|p| p.map(f32::to_bits)), known);
        self.cached(key, |cache| {
            Ok(self.trace_with_hint(camera, target, None, cache)?
                || self.edge_visible(eye, target, known, cache)?)
        })
    }

    pub(super) fn target_visible(
        &self,
        observer: Point,
        target: Point,
        car_heading: Option<f32>,
    ) -> bool {
        let heading = car_heading.filter(|h| h.is_finite());
        let key = Sightline::Vehicle(
            [observer, target].map(|p| p.map(f32::to_bits)),
            heading.map(f32::to_bits),
        );
        self.cached(key, |cache| {
            self.trace_with_hint(observer, target, heading, cache)
        })
    }

    fn trace_with_hint(
        &self,
        observer: Point,
        target: Point,
        heading: Option<f32>,
        cache: &mut Cache,
    ) -> Result<bool> {
        let hint = cache.recall_blocker(observer, target);
        let visible = self.trace(observer, target, heading, cache)?;
        if !visible {
            cache.hints[hint] = cache.last_blocker;
        }
        Ok(visible)
    }

    fn cached(&self, key: Sightline, trace: impl FnOnce(&mut Cache) -> Result<bool>) -> bool {
        if self.blocks.is_empty() && self.layer.is_none() && self.props.is_none() {
            return true;
        }
        let mut cache = self.cache.borrow_mut();
        if let Some(&answer) = cache.answers.get(&key) {
            return answer;
        }
        match trace(&mut cache) {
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

    fn edge_visible(
        &self,
        eye: Point,
        [x, y, z]: Point,
        known: bool,
        cache: &mut Cache,
    ) -> Result<bool> {
        let chest = [x, y, z + 0.4];
        let direction @ [dx, dy, _] = subtract(chest, eye);
        let distance = (dx * dx + dy * dy).sqrt();
        if distance < 0.01 {
            return Ok(false);
        }
        if distance > EDGE_DEPTH * 2.0 {
            let step = direction.map(|d| d * (EDGE_DEPTH / distance));
            let start = std::array::from_fn(|i| eye[i] + step[i]);
            if !self.sample_clear(start, subtract(chest, step), cache)? {
                return Ok(false);
            }
        }
        for width in std::iter::once(EDGE_ENTER).chain(known.then_some(EDGE_STAY)) {
            let scale = width / distance;
            for (from, center) in [(eye, chest), (chest, eye)] {
                for side in [-scale, scale] {
                    let edge = [center[0] + dy * side, center[1] - dx * side, center[2]];
                    if self.sample_clear(from, edge, cache)?
                        && self.sample_clear(center, edge, cache)?
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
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
        let ray = Ray::new(eye, subtract(sample, eye));
        let known = cache.recent.blocker(ray);
        let found = match known {
            None => self.blocker(ray, cache)?,
            _ => known,
        };
        let Some(blocker) = found else {
            return Ok(true);
        };
        if known.is_none() {
            cache.remember(blocker);
        }
        cache.last_blocker = blocker;
        Ok(false)
    }

    fn blocker(&self, ray: Ray, cache: &mut Cache) -> Result<Option<Face>> {
        let hit = self.map_blocker(ray, cache)?;
        Ok(hit.or_else(|| self.props.as_ref()?.blocker(ray)))
    }

    fn map_blocker(&self, ray: Ray, cache: &mut Cache) -> Result<Option<Face>> {
        let hit = self.nearest_block(ray, cache)?;
        match &self.layer {
            Some(layer) if hit.is_none() => layer.blocker(ray, &mut layer.cache.borrow_mut()),
            _ => Ok(hit),
        }
    }

    fn nearest_block(&self, ray: Ray, cache: &mut Cache) -> Result<Option<Face>> {
        self.tree
            .find(ray, |key| {
                cache
                    .page(key, &self.blocks[key])
                    .map(|page| page.mesh.blocker(ray))
                    .transpose()
            })
            .transpose()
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

    fn recall_blocker(&mut self, eye: Point, target: Point) -> usize {
        self.hints.resize(HINTS, Face::default());
        let slot = [eye, target]
            .as_flattened()
            .iter()
            .fold(0, |hash: u32, value| {
                let cell = (value / HINT_METERS).floor() as i32;
                (hash.rotate_left(5) ^ cell as u32).wrapping_mul(0x9e37_79b9)
            }) as usize
            >> 19;
        let hint = self.hints[slot];
        self.remember(hint);
        slot
    }

    fn remember(&mut self, blocker: Face) {
        self.recent.set(self.oldest, blocker);
        self.oldest = (self.oldest + 1) % LANES;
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
                mesh: Mesh::default(),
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
        page.mesh.rebuild(&self.source.triangles);
        Ok(index)
    }
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot([a, b, c]: Point, [x, y, z]: Point) -> f32 {
    a * x + b * y + c * z
}
