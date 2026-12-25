use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use super::{
    Bounds, Point, Ray, Triangle, crosses,
    maps::{Entity, Transform},
    storage::{MAX_COORDINATE, open_file},
    subtract,
    tree::Tree,
};

pub(super) const FILE: &str = "fog-of-war-props.bin";
const MAGIC: &[u8; 8] = b"FXPROPS1";
const HEADER: usize = 48;
const MAX_INDEX: usize = 128 * 1024 * 1024;
const TRIANGLE_BYTES: usize = 36;
const MOVABLE: u16 = 1;
const SAME_PLACE: f32 = 0.5;

pub(super) struct Model {
    triangles: Vec<Triangle>,
    tree: Tree,
    bounds: Bounds,
    movable: bool,
}

struct Placement {
    model: u32,
    transform: Transform,
}

struct Group {
    map: u32,
    interior: u32,
    placements: Vec<Placement>,
}

struct Entry {
    movable: bool,
    triangles: u16,
    offset: u32,
    packed: u32,
    model: Option<Arc<Model>>,
}

pub(super) struct Library {
    file: File,
    shapes: u64,
    models: HashMap<u32, Entry>,
    hashes: Vec<u32>,
    groups: Vec<Group>,
}

struct Instance {
    model: Arc<Model>,
    transform: Transform,
    bounds: Bounds,
}

pub(super) struct Props {
    instances: Vec<Instance>,
    tree: Tree,
    movable: Vec<([i32; 2], u32)>,
    displaced: HashMap<u16, Vec<u32>>,
    absent: HashSet<u32>,
}

struct Reader<'a>(&'a [u8]);

impl Model {
    pub(super) fn new(triangles: Vec<Triangle>, movable: bool) -> Option<Self> {
        if triangles.is_empty() {
            return None;
        }
        let mut tree = Tree::default();
        tree.rebuild(&triangles);
        Some(Self {
            bounds: Bounds::around(&triangles),
            triangles,
            tree,
            movable,
        })
    }

    #[cfg(test)]
    pub(super) fn extent(&self) -> (Point, Point) {
        (self.bounds.min, self.bounds.max)
    }
}

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk().context("truncated prop data")?;
        self.0 = tail;
        Ok(*head)
    }

    fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn half(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes()?))
    }

    fn vector<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut vector = [0.; N];
        for value in &mut vector {
            *value = f32::from_le_bytes(self.bytes()?);
            ensure!(value.abs() <= MAX_COORDINATE, "invalid prop coordinate");
        }
        Ok(vector)
    }
}

impl Library {
    pub(super) fn load(root: &Path) -> Result<Self> {
        let path = root.join(FILE);
        let mut file = open_file(&path).with_context(|| format!("opening {}", path.display()))?;
        let mut header = [0; HEADER];
        file.read_exact(&mut header)?;
        ensure!(header.starts_with(MAGIC), "unrecognized prop format");
        let field = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        let (size, packed) = (field(8) as usize, field(12));
        ensure!(size <= MAX_INDEX, "prop index is too large");
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 256 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        ensure!(digest.finalize()[..] == header[16..], "corrupt prop data");
        let mut library = Self {
            shapes: HEADER as u64 + u64::from(packed),
            file,
            models: HashMap::new(),
            hashes: Vec::new(),
            groups: Vec::new(),
        };
        let index = library.read(HEADER as u64, packed, size)?;
        library.parse(&index)?;
        Ok(library)
    }

    fn read(&mut self, offset: u64, packed: u32, size: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.file.seek(SeekFrom::Start(offset))?;
        (&self.file)
            .take(u64::from(packed))
            .read_to_end(&mut bytes)?;
        let data = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes, size)
            .map_err(|_| anyhow::anyhow!("corrupt prop data"))?;
        ensure!(data.len() == size, "invalid prop data length");
        Ok(data)
    }

    fn parse(&mut self, index: &[u8]) -> Result<()> {
        let mut reader = Reader(index);
        for _ in 0..reader.word()? {
            let hash = reader.word()?;
            self.hashes.push(hash);
            self.models.insert(
                hash,
                Entry {
                    movable: reader.half()? & MOVABLE != 0,
                    triangles: reader.half()?,
                    offset: reader.word()?,
                    packed: reader.word()?,
                    model: None,
                },
            );
        }
        for _ in 0..reader.word()? {
            let (map, interior) = (reader.word()?, reader.word()?);
            let placements = (0..reader.word()?)
                .map(|_| {
                    let index = reader.word()? as usize;
                    let model = *self.hashes.get(index).context("invalid prop model index")?;
                    let entity = Entity {
                        position: reader.vector()?,
                        rotation: reader.vector()?,
                        scale: reader.vector()?,
                    };
                    Ok(Placement {
                        model,
                        transform: entity.transform(true),
                    })
                })
                .collect::<Result<_>>()?;
            self.groups.push(Group {
                map,
                interior,
                placements,
            });
        }
        ensure!(reader.0.is_empty(), "unexpected prop data");
        Ok(())
    }

    pub(super) fn is_movable(&self, hash: u32) -> Option<bool> {
        self.models.get(&hash).map(|entry| entry.movable)
    }

    pub(super) fn model(&mut self, hash: u32) -> Result<Option<Arc<Model>>> {
        let Some(entry) = self.models.get(&hash) else {
            return Ok(None);
        };
        if let Some(model) = &entry.model {
            return Ok(Some(model.clone()));
        }
        let &Entry {
            movable,
            triangles,
            offset,
            packed,
            ..
        } = entry;
        let data = self.read(
            self.shapes + u64::from(offset),
            packed,
            usize::from(triangles) * TRIANGLE_BYTES,
        )?;
        let mut reader = Reader(&data);
        let triangles = (0..triangles)
            .map(|_| Ok([reader.vector()?, reader.vector()?, reader.vector()?]))
            .collect::<Result<_>>()?;
        let model = Model::new(triangles, movable)
            .context("empty prop model")
            .map(Arc::new)?;
        if let Some(entry) = self.models.get_mut(&hash) {
            entry.model = Some(model.clone());
        }
        Ok(Some(model))
    }

    pub(super) fn placed(
        &mut self,
        replaced: impl Fn(u32, u32) -> bool,
    ) -> Result<Vec<(Arc<Model>, Transform)>> {
        let mut placed = Vec::new();
        for group in std::mem::take(&mut self.groups) {
            if replaced(group.map, group.interior) {
                continue;
            }
            for placement in group.placements {
                if let Some(model) = self.model(placement.model)? {
                    placed.push((model, placement.transform));
                }
            }
        }
        Ok(placed)
    }
}

fn cell(value: f32) -> i32 {
    value.floor() as i32
}

impl Props {
    pub(super) fn new(placed: Vec<(Arc<Model>, Transform)>) -> Option<Self> {
        let mut instances: Vec<_> = placed
            .into_iter()
            .filter(|(_, transform)| transform.is_invertible())
            .map(|(model, transform)| Instance {
                bounds: model.bounds.transformed(transform),
                model,
                transform,
            })
            .collect();
        if instances.is_empty() {
            return None;
        }
        let tree = Tree::index(&mut instances, |instance| instance.bounds);
        let mut movable: Vec<_> = instances
            .iter()
            .enumerate()
            .filter(|(_, instance)| instance.model.movable)
            .map(|(i, instance)| {
                let [x, y, _] = instance.transform.origin();
                ([cell(x), cell(y)], i as u32)
            })
            .collect();
        movable.sort_unstable();
        Some(Self {
            instances,
            tree,
            movable,
            displaced: HashMap::new(),
            absent: HashSet::new(),
        })
    }

    pub(super) fn len(&self) -> usize {
        self.instances.len()
    }

    pub(super) fn blocker(&self, ray: Ray) -> Option<Triangle> {
        self.tree.intersections(ray).flatten().find_map(|index| {
            let instance = &self.instances[index];
            if !instance.bounds.intersects(ray) || self.absent.contains(&(index as u32)) {
                return None;
            }
            let transform = instance.transform;
            let local = Ray::new(
                transform.to_local(subtract(ray.origin, transform.origin())),
                transform.to_local(ray.direction),
            );
            let model = &instance.model;
            model
                .tree
                .intersections(local)
                .flatten()
                .find(|&i| crosses(local.origin, local.direction, &model.triangles[i]))
                .map(|i| model.triangles[i].map(|point| transform.apply(point)))
        })
    }

    pub(super) fn displace(&mut self, object: u16, position: Point) -> bool {
        let [x, y, _] = position;
        let mut found = Vec::new();
        for column in cell(x - SAME_PLACE)..=cell(x + SAME_PLACE) {
            for row in cell(y - SAME_PLACE)..=cell(y + SAME_PLACE) {
                let key = [column, row];
                let start = self.movable.partition_point(|&(other, _)| other < key);
                found.extend(
                    self.movable[start..]
                        .iter()
                        .take_while(|&&(other, _)| other == key)
                        .map(|&(_, index)| index)
                        .filter(|&index| {
                            let origin = self.instances[index as usize].transform.origin();
                            subtract(origin, position)
                                .iter()
                                .map(|d| d * d)
                                .sum::<f32>()
                                <= SAME_PLACE.powi(2)
                        }),
                );
            }
        }
        if found.is_empty() {
            return false;
        }
        self.absent.extend(&found);
        self.displaced.insert(object, found);
        true
    }

    pub(super) fn restore(&mut self, object: u16) -> bool {
        if self.displaced.remove(&object).is_none() {
            return false;
        }
        self.absent = self.displaced.values().flatten().copied().collect();
        true
    }
}
