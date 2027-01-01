mod maps;
mod mesh;
mod pack;
mod pages;
mod props;
mod storage;
#[cfg(test)]
mod tests;
mod tree;

use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::Result;

pub(super) use maps::{MapCollision, MapLayers};
use mesh::{Face, Mesh, Pack};
pub(crate) use pack::pack_fog_of_war;
use pages::Pages;
use props::Props;
use storage::{Block, Storage};
use tree::{Bounds, LANES, Tree};

use crate::server::onesync::world::MapAnswers;

const MAX_CACHED_TRIANGLES: usize = 1_572_864;
const MAX_ANSWERS: usize = 131_072;
const SHARDS: usize = 64;
const HINTS: usize = 8192;
const HINT_METERS: f32 = 2.;
const EDGE_DEPTH: f32 = 3.0;
const EDGE_HOLD: f32 = 0.4;
pub(super) const DEFAULT_PADDING: f32 = 1.2;
pub(super) const MAX_PADDING: f32 = 5.0;
const SOLID_DEPTH: f32 = 0.3;
const PROP_MARGIN: f32 = 0.4;
const GROUND_TOLERANCE: f32 = 0.1;
const SAME_GROUND: f32 = 0.001;
const WORLD_BOTTOM: f32 = -300.0;
const MIN_SLOPE: f32 = 1e-30;
const MAX_INVERSE: f32 = 1e30;

type Point = [f32; 3];
type Triangle = [Point; 3];
type Shared = Arc<Mutex<Option<Arc<Geometry>>>>;

pub(super) struct SharedMap(Shared);

pub(super) struct CollisionMap {
    geometry: Arc<Geometry>,
    shared: Shared,
    scratch: RefCell<Scratch>,
    helpers: Vec<RefCell<Scratch>>,
}

struct Geometry {
    blocks: Vec<Block>,
    tree: Tree,
    pages: Pages<Storage>,
    answers: Vec<Mutex<HashMap<Sightline, bool>>>,
    reported_error: AtomicBool,
    padding: f32,
    layer: Option<Box<Geometry>>,
    props: Option<Props>,
}

#[derive(Default)]
struct Scratch {
    recent: Pack,
    oldest: usize,
    last_blocker: Face,
    hints: Vec<Face>,
}

#[derive(Clone, Copy)]
pub(super) struct MapView<'a> {
    geometry: &'a Geometry,
    scratch: &'a RefCell<Scratch>,
}

pub(super) struct WorkerMap<'a> {
    geometry: &'a Geometry,
    scratch: &'a mut RefCell<Scratch>,
}

#[derive(PartialEq, Eq, Hash)]
enum Sightline {
    Player([[u32; 3]; 3], bool),
    Vehicle([[u32; 3]; 2], Option<u32>),
    Segment([[u32; 3]; 2]),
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

impl Sightline {
    fn shard(&self) -> usize {
        let points: &[[u32; 3]] = match self {
            Self::Player(points, _) => points,
            Self::Vehicle(points, _) | Self::Segment(points) => points,
        };
        let mixed = points.as_flattened().iter().fold(0, |hash: u32, bits| {
            (hash.rotate_left(5) ^ bits).wrapping_mul(0x9e37_79b9)
        });
        mixed as usize >> 26
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl WorkerMap<'_> {
    pub(super) fn view(&self) -> MapView<'_> {
        MapView {
            geometry: self.geometry,
            scratch: self.scratch,
        }
    }
}

impl SharedMap {
    fn ask<T>(&self, question: impl FnOnce(&Geometry) -> T) -> T {
        let shared = locked(&self.0);
        question(shared.as_ref().expect("map shared between changes"))
    }
}

impl MapAnswers for SharedMap {
    fn line_of_sight(&self, from: Point, to: Point) -> bool {
        self.ask(|geometry| {
            let clear = geometry.segment_clear(from, to);
            clear.unwrap_or_else(|error| geometry.read_failure(error))
        })
    }

    fn ground(&self, point: Point) -> Option<f32> {
        self.ask(|geometry| {
            geometry.ground(point).unwrap_or_else(|error| {
                geometry.read_failure(error);
                None
            })
        })
    }
}

impl CollisionMap {
    pub(super) fn load(root: &Path) -> Result<Self> {
        let (source, mut blocks) = Storage::open(root)?;
        let tree = Tree::index(&mut blocks, |block| block.bounds);
        let geometry = Arc::new(Geometry {
            pages: Pages::new(
                source,
                blocks.len(),
                MAX_CACHED_TRIANGLES,
                2 * MAX_CACHED_TRIANGLES,
            ),
            blocks,
            tree,
            answers: (0..SHARDS).map(|_| Mutex::default()).collect(),
            reported_error: AtomicBool::new(false),
            padding: DEFAULT_PADDING,
            layer: None,
            props: None,
        });
        Ok(Self {
            shared: Arc::new(Mutex::new(Some(Arc::clone(&geometry)))),
            geometry,
            scratch: RefCell::default(),
            helpers: Vec::new(),
        })
    }

    pub(super) fn view(&self) -> MapView<'_> {
        MapView {
            geometry: &self.geometry,
            scratch: &self.scratch,
        }
    }

    pub(super) fn answers(&self) -> SharedMap {
        SharedMap(Arc::clone(&self.shared))
    }

    fn into_geometry(self) -> Geometry {
        locked(&self.shared).take();
        Arc::into_inner(self.geometry).expect("map used only here")
    }

    fn change<T>(&mut self, change: impl FnOnce(&mut Geometry) -> T) -> T {
        let mut shared = locked(&self.shared);
        shared.take();
        let result = change(Arc::get_mut(&mut self.geometry).expect("map used only here"));
        *shared = Some(Arc::clone(&self.geometry));
        result
    }

    pub(super) fn workers(&mut self, count: usize) -> impl Iterator<Item = WorkerMap<'_>> {
        if self.helpers.len() + 1 < count {
            self.helpers.resize_with(count - 1, RefCell::default);
        }
        std::iter::once(&mut self.scratch)
            .chain(&mut self.helpers)
            .take(count)
            .map(|scratch| WorkerMap {
                geometry: &self.geometry,
                scratch,
            })
    }

    pub(super) fn trim(&mut self) {
        self.change(Geometry::trim);
    }

    pub(super) fn set_padding(&mut self, padding: f32) {
        if self.geometry.padding != padding {
            self.change(|geometry| geometry.padding = padding);
            self.forget_answers();
        }
    }

    pub(super) fn set_layers(&mut self, layers: MapLayers) {
        self.change(|geometry| {
            geometry.layer = layers.map.map(|map| Box::new(map.into_geometry()));
            geometry.props = layers.props;
        });
        self.forget_answers();
    }

    pub(super) fn displace_prop(&mut self, object: u16, position: Point) {
        if self.geometry.props.is_some()
            && self.change(|geometry| {
                let props = geometry.props.as_mut();
                props.is_some_and(|props| props.displace(object, position))
            })
        {
            self.forget_answers();
        }
    }

    pub(super) fn restore_prop(&mut self, object: u16) {
        if self.geometry.props.is_some()
            && self.change(|geometry| {
                let props = geometry.props.as_mut();
                props.is_some_and(|props| props.restore(object))
            })
        {
            self.forget_answers();
        }
    }

    fn forget_answers(&mut self) {
        for answers in &self.geometry.answers {
            locked(answers).clear();
        }
        self.scratch = RefCell::default();
        self.helpers.clear();
    }

    pub(super) fn clear_cache(&mut self) {
        self.change(|geometry| {
            geometry.clear_pages();
            for answers in &mut geometry.answers {
                *answers = Mutex::default();
            }
        });
        self.scratch = RefCell::default();
        self.helpers = Vec::new();
    }

    #[cfg(test)]
    pub(super) fn clear_segment(&self, from: Point, to: Point) -> bool {
        self.view().clear_segment(from, to)
    }

    #[cfg(test)]
    pub(super) fn target_visible(
        &self,
        observer: Point,
        target: Point,
        car_heading: Option<f32>,
    ) -> bool {
        self.view().target_visible(observer, target, car_heading)
    }

    #[cfg(test)]
    pub(super) fn player_visible(
        &self,
        camera: Point,
        eye: Point,
        target: Point,
        known: bool,
    ) -> bool {
        self.view().player_visible(camera, eye, target, known)
    }

    #[cfg(test)]
    pub(super) fn visible(&self, [x, y, z]: Point, target: Point) -> bool {
        self.visible_from([x, y, z + 0.65], target)
    }

    #[cfg(test)]
    pub(super) fn visible_from(&self, observer: Point, target: Point) -> bool {
        self.player_visible(observer, observer, target, false)
    }
}

impl MapView<'_> {
    pub(super) fn is_complete(&self) -> bool {
        !self.geometry.reported_error.load(Ordering::Relaxed)
    }

    pub(super) fn clear_segment(&self, from: Point, to: Point) -> bool {
        let key = Sightline::Segment([from, to].map(|p| p.map(f32::to_bits)));
        self.cached(key, |_| self.geometry.segment_clear(from, to))
    }

    pub(super) fn world_clear(&self, from: Point, to: Point) -> bool {
        match self
            .geometry
            .map_blocker(Ray::new(from, subtract(to, from)))
        {
            Ok(hit) => hit.is_none(),
            Err(error) => self.geometry.read_failure(error),
        }
    }

    pub(super) fn world_hides(&self, from: Point, points: impl IntoIterator<Item = Point>) -> bool {
        points.into_iter().all(|point| {
            let ray = Ray::new(from, subtract(point, from));
            match self.geometry.map_blocker(ray) {
                Ok(hit) => hit.is_some(),
                Err(error) => self.geometry.read_failure(error),
            }
        })
    }

    pub(super) fn solid_wall_between(&self, from: Point, to: Point) -> bool {
        self.crosses_solid_wall(from, to)
            .unwrap_or_else(|error| self.geometry.read_failure(error))
    }

    fn crosses_solid_wall(&self, from: Point, to: Point) -> Result<bool> {
        let direction = subtract(to, from);
        let part = |start: f32, end: f32| {
            let origin = std::array::from_fn(|axis| from[axis] + direction[axis] * start);
            Ray::new(origin, direction.map(|d| d * (end - start)))
        };
        let ray = part(0., 1.);
        let Some(face) = self.geometry.map_blocker(ray)? else {
            return Ok(false);
        };
        let [near, far] = face.crossing(ray, SOLID_DEPTH);
        Ok(
            near > 0. && self.geometry.map_blocker(part(0., near))?.is_some()
                || far < 1. && self.geometry.map_blocker(part(far, 1.))?.is_some(),
        )
    }

    pub(super) fn player_visible(
        &self,
        camera: Point,
        eye: Point,
        target: Point,
        known: bool,
    ) -> bool {
        let key = Sightline::Player([camera, eye, target].map(|p| p.map(f32::to_bits)), known);
        self.cached(key, |scratch| {
            Ok(self.trace_with_hint(camera, target, None, scratch)?
                || self.edge_visible(eye, target, known, scratch)?)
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
        self.cached(key, |scratch| {
            self.trace_with_hint(observer, target, heading, scratch)
        })
    }

    fn trace_with_hint(
        &self,
        observer: Point,
        target: Point,
        heading: Option<f32>,
        scratch: &mut Scratch,
    ) -> Result<bool> {
        let hint = scratch.recall_blocker(observer, target);
        let visible = self.trace(observer, target, heading, scratch)?;
        if !visible {
            scratch.hints[hint] = scratch.last_blocker;
        }
        Ok(visible)
    }

    fn cached(&self, key: Sightline, trace: impl FnOnce(&mut Scratch) -> Result<bool>) -> bool {
        let geometry = self.geometry;
        if geometry.blocks.is_empty() && geometry.layer.is_none() && geometry.props.is_none() {
            return true;
        }
        let answers = &geometry.answers[key.shard()];
        if let Some(&answer) = locked(answers).get(&key) {
            return answer;
        }
        match trace(&mut self.scratch.borrow_mut()) {
            Ok(answer) => {
                let mut answers = locked(answers);
                if answers.len() == MAX_ANSWERS / SHARDS {
                    answers.clear();
                }
                answers.insert(key, answer);
                answer
            }
            Err(error) => geometry.read_failure(error),
        }
    }

    fn edge_visible(
        &self,
        eye: Point,
        [x, y, z]: Point,
        known: bool,
        scratch: &mut Scratch,
    ) -> Result<bool> {
        let padding = self.geometry.padding;
        if padding <= 0. {
            return Ok(false);
        }
        let chest = [x, y, z + 0.4];
        let direction @ [dx, dy, _] = subtract(chest, eye);
        let distance = (dx * dx + dy * dy).sqrt();
        if distance < 0.01 {
            return Ok(false);
        }
        if distance > EDGE_DEPTH * 2.0 {
            let step = direction.map(|d| d * (EDGE_DEPTH / distance));
            let start = std::array::from_fn(|i| eye[i] + step[i]);
            if !self.sample_clear(start, subtract(chest, step), scratch)? {
                return Ok(false);
            }
        }
        for width in std::iter::once(padding).chain(known.then_some(padding + EDGE_HOLD)) {
            let scale = width / distance;
            for (from, center) in [(eye, chest), (chest, eye)] {
                for side in [-scale, scale] {
                    let edge = [center[0] + dy * side, center[1] - dx * side, center[2]];
                    if self.sample_clear(from, edge, scratch)?
                        && self.sample_clear(center, edge, scratch)?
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
        scratch: &mut Scratch,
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
            if self.sample_clear(eye, sample, scratch)? {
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
                    if self.sample_clear(eye, corner, scratch)?
                        && self
                            .geometry
                            .blocker(Ray::new(center, subtract(corner, center)))?
                            .is_none()
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn sample_clear(&self, eye: Point, sample: Point, scratch: &mut Scratch) -> Result<bool> {
        let ray = Ray::new(eye, subtract(sample, eye));
        let known = scratch.recent.blocker(ray);
        let found = match known {
            None => self.geometry.blocker(ray)?,
            _ => known,
        };
        let Some(blocker) = found else {
            return Ok(true);
        };
        if known.is_none() {
            scratch.remember(blocker);
        }
        scratch.last_blocker = blocker;
        Ok(false)
    }
}

impl Geometry {
    fn segment_clear(&self, from: Point, to: Point) -> Result<bool> {
        let direction @ [dx, dy, _] = subtract(to, from);
        if self.map_blocker(Ray::new(from, direction))?.is_some() {
            return Ok(false);
        }
        let Some(props) = &self.props else {
            return Ok(true);
        };
        let scale = PROP_MARGIN / dx.hypot(dy).max(0.01);
        for side in [0., -scale, scale] {
            let start = [from[0] + dy * side, from[1] - dx * side, from[2]];
            if props.blocker(Ray::new(start, direction))?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn blocker(&self, ray: Ray) -> Result<Option<Face>> {
        match (self.map_blocker(ray)?, &self.props) {
            (None, Some(props)) => props.blocker(ray),
            (hit, _) => Ok(hit),
        }
    }

    fn ground(&self, [x, y, z]: Point) -> Result<Option<f32>> {
        let top = z + GROUND_TOLERANCE;
        let mut depth = top - WORLD_BOTTOM;
        let mut found = None;
        while depth > 0. {
            let ray = Ray::new([x, y, top], [0., 0., -depth]);
            let Some(face) = self.blocker(ray)? else {
                break;
            };
            let [place, _] = face.crossing(ray, 0.);
            found = Some(top - depth * place);
            depth = depth * place - SAME_GROUND;
        }
        Ok(found)
    }

    fn map_blocker(&self, ray: Ray) -> Result<Option<Face>> {
        let hit = self
            .tree
            .find(ray, |key| self.page_blocker(key, ray).transpose())
            .transpose()?;
        match &self.layer {
            Some(layer) if hit.is_none() => layer.blocker(ray),
            _ => Ok(hit),
        }
    }

    fn page_blocker(&self, key: usize, ray: Ray) -> Result<Option<Face>> {
        self.pages.blocker(key, ray, |source| {
            source.read(&self.blocks[key])?;
            let mut mesh = Mesh::default();
            mesh.rebuild(&source.triangles);
            Ok(mesh)
        })
    }

    fn trim(&mut self) {
        self.pages.trim();
        if let Some(props) = &mut self.props {
            props.trim();
        }
        if let Some(layer) = &mut self.layer {
            layer.trim();
        }
    }

    fn clear_pages(&mut self) {
        self.pages.clear();
        if let Some(props) = &mut self.props {
            props.clear_pages();
        }
        if let Some(layer) = &mut self.layer {
            layer.clear_pages();
        }
    }

    fn read_failure(&self, error: anyhow::Error) -> bool {
        if !self.reported_error.swap(true, Ordering::Relaxed) {
            crate::console::error!("Fog of war could not read collision data: {error:#}");
        }
        false
    }
}

impl Scratch {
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
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot([a, b, c]: Point, [x, y, z]: Point) -> f32 {
    a * x + b * y + c * z
}
