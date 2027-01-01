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
    Bounds, Face, Mesh, Point, Ray, Triangle,
    maps::{Entity, Transform},
    pack::order_triangles,
    pages::Pages,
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
const SHELL: u16 = 2;
const MAX_IDLE_TRIANGLES: usize = 524_288;
pub(super) const SAME_PLACE: f32 = 0.5;

pub(super) struct Model {
    shape: Shape,
    bounds: Bounds,
    movable: bool,
}

enum Shape {
    Open(Vec<Triangle>),
    Packed { part: Part, checksum: u32 },
}

#[derive(Clone)]
struct Part {
    file: Arc<File>,
    offset: u64,
    packed: u32,
    triangles: u16,
}

struct Placement {
    model: u32,
    transform: Transform,
}

struct Group {
    map: u32,
    interior: u32,
    scripted: bool,
    placements: Vec<Placement>,
}

struct Interior {
    shell: Vec<u32>,
    places: Vec<(u32, Transform)>,
}

struct Entry {
    movable: bool,
    shell: bool,
    part: Part,
    model: Option<Arc<Model>>,
}

pub(super) struct Library {
    models: HashMap<u32, Entry>,
    hashes: Vec<u32>,
    groups: Vec<Group>,
    interiors: HashMap<u32, Interior>,
}

#[derive(Clone, Copy)]
struct Instance {
    model: u32,
    transform: Transform,
}

pub(super) struct Props {
    instances: Vec<Instance>,
    models: Pages<Vec<Arc<Model>>>,
    tree: Tree,
    movable: Vec<([i32; 2], u32)>,
    displaced: HashMap<u16, Vec<u32>>,
    absent: HashSet<u32>,
}

struct Reader<'a>(&'a [u8]);

impl Placement {
    fn key(&self) -> (u32, [u32; 3]) {
        (self.model, self.transform.origin().map(f32::to_bits))
    }
}

impl Model {
    pub(super) fn new(triangles: Vec<Triangle>, movable: bool) -> Option<Self> {
        (!triangles.is_empty()).then(|| Self {
            bounds: Bounds::around(triangles.as_flattened()),
            shape: Shape::Open(triangles),
            movable,
        })
    }

    fn mesh(&self) -> Result<Mesh> {
        let mut triangles = match &self.shape {
            Shape::Open(triangles) => triangles.clone(),
            Shape::Packed { part, checksum } => {
                let (triangles, found) = part
                    .read()
                    .with_context(|| format!("reading {FILE} again"))?;
                ensure!(found == *checksum, "{FILE} changed after startup");
                triangles
            }
        };
        order_triangles(&mut triangles);
        let mut mesh = Mesh::default();
        mesh.rebuild(&triangles);
        Ok(mesh)
    }

    #[cfg(test)]
    pub(super) fn extent(&self) -> (Point, Point) {
        (self.bounds.min, self.bounds.max)
    }
}

impl Part {
    fn read(&self) -> Result<(Vec<Triangle>, u32)> {
        let size = usize::from(self.triangles) * TRIANGLE_BYTES;
        let (data, checksum) = read(&self.file, self.offset, self.packed, size)?;
        let (values, _) = data.as_chunks::<4>();
        let values: Vec<_> = values.iter().map(|&v| f32::from_le_bytes(v)).collect();
        ensure!(
            values.iter().all(|value| value.abs() <= MAX_COORDINATE),
            "invalid prop coordinate"
        );
        let (points, _) = values.as_chunks::<3>();
        Ok((points.as_chunks::<3>().0.to_vec(), checksum))
    }
}

fn read(mut file: &File, offset: u64, packed: u32, size: usize) -> Result<(Vec<u8>, u32)> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(offset))?;
    file.take(u64::from(packed)).read_to_end(&mut bytes)?;
    let data = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes, size)
        .map_err(|_| anyhow::anyhow!("corrupt prop data"))?;
    ensure!(data.len() == size, "invalid prop data length");
    Ok((data, crc32fast::hash(&bytes)))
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
        let (index, _) = read(&file, HEADER as u64, packed, size)?;
        let mut library = Self {
            models: HashMap::new(),
            hashes: Vec::new(),
            groups: Vec::new(),
            interiors: HashMap::new(),
        };
        library.parse(&index, &Arc::new(file), HEADER as u64 + u64::from(packed))?;
        Ok(library)
    }

    fn parse(&mut self, index: &[u8], file: &Arc<File>, shapes: u64) -> Result<()> {
        let mut reader = Reader(index);
        for _ in 0..reader.word()? {
            let hash = reader.word()?;
            let kind = reader.half()?;
            self.hashes.push(hash);
            self.models.insert(
                hash,
                Entry {
                    movable: kind & MOVABLE != 0,
                    shell: kind & SHELL != 0,
                    part: Part {
                        file: file.clone(),
                        triangles: reader.half()?,
                        offset: shapes + u64::from(reader.word()?),
                        packed: reader.word()?,
                    },
                    model: None,
                },
            );
        }
        for _ in 0..reader.word()? {
            let (map, interior) = (reader.word()?, reader.word()?);
            let mut scripted = false;
            let placements = (0..reader.word()?)
                .map(|_| {
                    let index = reader.word()? as usize;
                    let model = *self.hashes.get(index).context("invalid prop model index")?;
                    let mut entity = Entity {
                        position: reader.vector()?,
                        rotation: reader.vector()?,
                        scale: reader.vector()?,
                    };
                    if entity.scale[0] == 0. {
                        scripted = true;
                        entity.scale[0] = 1.;
                    }
                    Ok(Placement {
                        model,
                        transform: entity.transform(true),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            if let Some(first) = placements.first()
                && self.is_shell(first.model)
            {
                self.interiors
                    .entry(interior)
                    .or_insert_with(|| Interior {
                        shell: placements.iter().map(|part| part.model).collect(),
                        places: Vec::new(),
                    })
                    .places
                    .push((map, first.transform));
            }
            self.groups.push(Group {
                map,
                interior,
                scripted,
                placements,
            });
        }
        ensure!(reader.0.is_empty(), "unexpected prop data");
        Ok(())
    }

    fn is_shell(&self, model: u32) -> bool {
        self.models.get(&model).is_some_and(|entry| entry.shell)
    }

    pub(super) fn interior_places(&self) -> impl Iterator<Item = (u32, u32, Transform)> + '_ {
        self.interiors.iter().flat_map(|(&interior, found)| {
            found
                .places
                .iter()
                .map(move |&(map, place)| (interior, map, place))
        })
    }

    pub(super) fn has_interior(&self, hash: u32) -> bool {
        self.interiors.contains_key(&hash)
    }

    pub(super) fn shell(&mut self, interior: u32) -> Result<Vec<Arc<Model>>> {
        let parts = self
            .interiors
            .get(&interior)
            .map(|found| found.shell.clone())
            .unwrap_or_default();
        parts
            .into_iter()
            .filter_map(|part| self.model(part).transpose())
            .collect()
    }

    pub(super) fn is_movable(&self, hash: u32) -> Option<bool> {
        self.models.get(&hash).map(|entry| entry.movable)
    }

    pub(super) fn model(&mut self, hash: u32) -> Result<Option<Arc<Model>>> {
        let Some(entry) = self.models.get_mut(&hash) else {
            return Ok(None);
        };
        if let Some(model) = &entry.model {
            return Ok(Some(model.clone()));
        }
        let (triangles, checksum) = entry.part.read()?;
        ensure!(!triangles.is_empty(), "empty prop model");
        let model = Arc::new(Model {
            bounds: Bounds::around(triangles.as_flattened()),
            shape: Shape::Packed {
                part: entry.part.clone(),
                checksum,
            },
            movable: entry.movable,
        });
        entry.model = Some(model.clone());
        Ok(Some(model))
    }

    fn extent(&mut self, group: &Group) -> Result<Bounds> {
        let mut extent = Bounds::EMPTY;
        for placement in &group.placements {
            if let Some(model) = self.model(placement.model)? {
                extent = extent.join(model.bounds.transformed(placement.transform));
            }
        }
        Ok(extent)
    }

    pub(super) fn placed(
        &mut self,
        replaced: impl Fn(u32, u32, bool) -> bool,
        occupied: impl Fn(u32, Bounds) -> bool,
    ) -> Result<Vec<(Arc<Model>, Transform)>> {
        let mut placed = Vec::new();
        let mut shells = HashSet::new();
        let mut groups = std::mem::take(&mut self.groups);
        groups.retain(|group| {
            let shell = group
                .placements
                .first()
                .is_some_and(|part| self.is_shell(part.model));
            let replaced = replaced(group.map, group.interior, shell);
            if replaced && shell {
                shells.extend(group.placements.iter().map(Placement::key));
            }
            !replaced
        });
        for group in groups {
            if group.scripted && occupied(group.interior, self.extent(&group)?) {
                continue;
            }
            for placement in group.placements {
                if self.is_shell(placement.model) && !shells.insert(placement.key()) {
                    continue;
                }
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
        let mut models = Vec::new();
        let mut known = HashMap::new();
        let mut instances: Vec<_> = placed
            .into_iter()
            .filter(|(_, transform)| transform.is_invertible())
            .map(|(model, transform)| {
                let bounds = model.bounds.transformed(transform);
                let model = *known.entry(Arc::as_ptr(&model)).or_insert_with(|| {
                    models.push(model);
                    models.len() as u32 - 1
                });
                (bounds, Instance { model, transform })
            })
            .collect();
        if instances.is_empty() {
            return None;
        }
        let tree = Tree::index(&mut instances, |&(bounds, _)| bounds);
        let instances: Vec<_> = instances.iter().map(|&(_, instance)| instance).collect();
        let mut movable: Vec<_> = instances
            .iter()
            .enumerate()
            .filter(|(_, instance)| models[instance.model as usize].movable)
            .map(|(i, instance)| {
                let [x, y, _] = instance.transform.origin();
                ([cell(x), cell(y)], i as u32)
            })
            .collect();
        movable.sort_unstable();
        let count = models.len();
        Some(Self {
            instances,
            models: Pages::new(models, count, MAX_IDLE_TRIANGLES, usize::MAX),
            tree,
            movable,
            displaced: HashMap::new(),
            absent: HashSet::new(),
        })
    }

    pub(super) fn blocker(&self, ray: Ray) -> Result<Option<Face>> {
        let visit = |index| {
            if self.absent.contains(&(index as u32)) {
                return None;
            }
            let Instance { model, transform } = &self.instances[index];
            let model = *model as usize;
            let local = Ray::new(
                transform.to_local(subtract(ray.origin, transform.origin())),
                transform.to_local(ray.direction),
            );
            self.models
                .blocker(model, local, |models| models[model].mesh())
                .transpose()
                .map(|hit| hit.map(|face| face.transformed(*transform)))
        };
        self.tree.find(ray, visit).transpose()
    }

    pub(super) fn trim(&mut self) {
        self.models.trim_one();
    }

    pub(super) fn clear_pages(&mut self) {
        self.models.clear();
    }

    #[cfg(test)]
    pub(super) fn loaded(&self) -> usize {
        super::locked(&self.models.loader).loaded.len()
    }

    #[cfg(test)]
    pub(super) fn keep_at_most(&mut self, packs: usize) {
        self.models.capacity = packs;
    }

    #[cfg(test)]
    pub(super) fn damage(&mut self, model: usize) {
        let mut loader = super::locked(&self.models.loader);
        let model = Arc::get_mut(&mut loader.source[model]).unwrap();
        if let Shape::Packed { checksum, .. } = &mut model.shape {
            *checksum ^= 1;
        }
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
