use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use anyhow::{Context, Result};

use super::{
    CollisionMap, Point, dot, pack,
    props::{FILE, Library, Model, Props},
    storage,
    tree::Bounds,
};
use crate::hash::rage_hash;

mod resource;
use resource::{Archetypes, Placement};
pub(super) use resource::{Entity, Transform};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 65_536;
const MAX_DEPTH: usize = 32;
const MAX_MAP_TRIANGLES: usize = 20_000_000;
const EXTRA_DIRECTORY: &str = "fog-of-war-maps";
const LOCAL_ORIGIN_DISTANCE: f32 = 400.0;

type Triangle = (u8, u16, [Point; 3]);

#[derive(Clone, PartialEq, Eq)]
struct Asset {
    resource: usize,
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Default)]
struct Issues {
    unreadable: Vec<String>,
    protected: Vec<String>,
    unplaced: Vec<String>,
}

#[derive(Default)]
pub(crate) struct MapCollision {
    assets: Option<Vec<Asset>>,
}

pub(crate) struct MapLayers {
    pub(super) map: Option<CollisionMap>,
    pub(super) props: Option<Props>,
}

struct Models {
    maps: HashSet<u32>,
    bounds: BTreeMap<String, PathAndHash>,
    drawables: HashMap<u32, PathBuf>,
    archetypes: Vec<Archetypes>,
    placements: Vec<Vec<Placement>>,
    manifests: HashSet<u32>,
}

struct PathAndHash {
    resource: usize,
    hash: u32,
    path: PathBuf,
}

struct RawWriter {
    file: BufWriter<File>,
    count: usize,
    skipped: usize,
}

impl MapCollision {
    pub(crate) fn update(
        &mut self,
        server_root: &Path,
        resources: &[PathBuf],
    ) -> Option<MapLayers> {
        let assets = find_assets(server_root, resources);
        if self.assets.as_ref() == Some(&assets) {
            return None;
        }
        let result = build(server_root, &assets, resources.len());
        crate::release_free_memory();
        self.assets = Some(assets);
        match result {
            Ok(layers) => Some(layers),
            Err(error) => {
                crate::console::error!(
                    "Fog of war could not load resource map collisions: {error:#}"
                );
                None
            }
        }
    }
}

fn find_assets(server_root: &Path, resources: &[PathBuf]) -> Vec<Asset> {
    let folders = resources
        .iter()
        .map(|root| root.join("stream"))
        .chain([server_root.join(EXTRA_DIRECTORY)]);
    let mut assets = Vec::new();
    let mut index = 0;
    for folder in folders {
        let before = assets.len();
        visit(&folder, index, 0, &mut assets);
        index += usize::from(assets.len() > before);
    }
    assets.sort_by(|a, b| (a.resource, &a.path).cmp(&(b.resource, &b.path)));
    assets
}

fn visit(directory: &Path, resource: usize, depth: usize, assets: &mut Vec<Asset>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH && !entry.file_name().as_encoded_bytes().starts_with(b".") {
                visit(&path, resource, depth + 1, assets);
            }
        } else if kind.is_file()
            && assets.len() < MAX_FILES
            && matches!(
                extension(&path).as_str(),
                "ybn" | "ymap" | "ytyp" | "ymf" | "ydr"
            )
            && let Ok(metadata) = entry.metadata()
        {
            assets.push(Asset {
                resource,
                path,
                size: metadata.len(),
                modified: metadata.modified().ok(),
            });
        }
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn collision_owner(name: &str) -> &str {
    let name = name.trim_start_matches('!');
    ["hi@", "ma@"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes)
}

fn load(path: &Path, issues: &mut Issues) -> Option<Vec<u8>> {
    match read(path) {
        Some(bytes) if !bytes.starts_with(b"RSC7") && is_protected(path, &bytes) => {
            issues.protected.push(label(path));
            None
        }
        Some(bytes) => match resource::unpack(&bytes) {
            Ok(data) => Some(data),
            Err(_) => {
                issues.unreadable.push(label(path));
                None
            }
        },
        None => {
            issues.unreadable.push(label(path));
            None
        }
    }
}

fn is_protected(path: &Path, bytes: &[u8]) -> bool {
    bytes.starts_with(b"FXAP")
        || path
            .ancestors()
            .skip(1)
            .take_while(|directory| !directory.ends_with("resources"))
            .any(|directory| directory.join(".fxap").exists())
}

fn label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn index(assets: &[Asset], resources: usize, issues: &mut Issues) -> Models {
    let mut models = Models {
        maps: HashSet::new(),
        bounds: BTreeMap::new(),
        drawables: HashMap::new(),
        archetypes: (0..=resources).map(|_| Archetypes::default()).collect(),
        placements: (0..=resources).map(|_| Vec::new()).collect(),
        manifests: HashSet::new(),
    };
    for asset in assets {
        let name = stem(&asset.path);
        let hash = rage_hash(collision_owner(&name).bytes());
        match extension(&asset.path).as_str() {
            "ybn" => {
                models.bounds.insert(
                    name,
                    PathAndHash {
                        resource: asset.resource,
                        hash,
                        path: asset.path.clone(),
                    },
                );
            }
            "ymf" => {
                if let Some(data) = read(&asset.path) {
                    models.manifests.extend(resource::manifest_words(&data));
                }
            }
            "ydr" => {
                models.drawables.insert(hash, asset.path.clone());
            }
            "ytyp" => {
                if let Some(data) = load(&asset.path, issues)
                    && resource::archetypes(&data, &mut models.archetypes[asset.resource]).is_none()
                {
                    issues.unreadable.push(label(&asset.path));
                }
            }
            _ => {
                models.maps.insert(hash);
                if let Some(data) = load(&asset.path, issues) {
                    match resource::placements(&data) {
                        Some(found) => models.placements[asset.resource].extend(found),
                        None => issues.unreadable.push(label(&asset.path)),
                    }
                }
            }
        }
    }
    models
}

fn build(server_root: &Path, assets: &[Asset], resources: usize) -> Result<MapLayers> {
    let mut issues = Issues::default();
    let models = index(assets, resources, &mut issues);
    let mut library = load_library(server_root);
    let props = models.props(library.as_mut(), &mut issues);
    let directory = tempfile::Builder::new().prefix("fx-fog-maps-").tempdir()?;
    let raw = directory.path().join("raw.bin");
    let mut writer = RawWriter::create(&raw)?;
    for (name, file) in &models.bounds {
        let Some(data) = load(&file.path, &mut issues) else {
            continue;
        };
        let Some(transforms) = models.bound_transforms(file, &data, library.as_ref()) else {
            issues.unplaced.push(format!("{name}.ybn"));
            continue;
        };
        for transform in transforms {
            if writer.bound(&data, 0, transform)?.is_none() {
                issues.unreadable.push(format!("{name}.ybn"));
                break;
            }
        }
    }
    for (&hash, transforms) in &models.static_models(library.as_ref()) {
        let path = &models.drawables[&hash];
        let Some(data) = load(path, &mut issues) else {
            continue;
        };
        let Some(bound) = resource::drawable_bound(&data) else {
            continue;
        };
        for &transform in transforms {
            if writer.bound(&data, bound, transform)?.is_none() {
                issues.unreadable.push(label(path));
                break;
            }
        }
    }
    let (count, skipped) = writer.finish()?;
    issues.report();
    if skipped != 0 {
        crate::console::info!(
            "^3Warning: Fog of War skipped {skipped} invalid or excess map triangles.^7"
        );
    }
    if count == 0 {
        return Ok(MapLayers { map: None, props });
    }
    let packed = directory.path().join("fog-of-war.bin");
    pack::pack(&raw, &packed)?;
    fs::remove_file(&raw)?;
    let map = CollisionMap::load(directory.path())?;
    Ok(MapLayers {
        map: Some(map),
        props,
    })
}

fn load_library(server_root: &Path) -> Option<Library> {
    if !server_root.join(FILE).exists() {
        return None;
    }
    Library::load(server_root)
        .inspect_err(|error| {
            crate::console::error!("Fog of War cannot use {FILE}: {error:#}");
        })
        .ok()
}

fn drawable_model(path: &Path, issues: &mut Issues) -> Option<Arc<Model>> {
    let data = load(path, issues)?;
    let mut triangles = Vec::new();
    resource::triangles(
        &data,
        resource::drawable_bound(&data)?,
        Transform::IDENTITY,
        0,
        &mut triangles,
    )?;
    let opaque = triangles
        .into_iter()
        .filter(|&(material, flags, vertices)| {
            storage::opaque(material, flags)
                && vertices
                    .iter()
                    .flatten()
                    .all(|value| value.abs() <= storage::MAX_COORDINATE)
        })
        .map(|(_, _, vertices)| vertices)
        .collect();
    Model::new(opaque, true).map(Arc::new)
}

impl Models {
    fn placement(&self, hash: u32) -> Vec<Transform> {
        self.placements
            .iter()
            .flatten()
            .filter(|placement| placement.active && placement.archetype == hash)
            .map(|placement| self.transform(placement))
            .collect()
    }

    fn interiors(&self) -> impl Iterator<Item = &Placement> {
        self.placements
            .iter()
            .flatten()
            .filter(|placement| placement.interior || self.is_interior(placement.archetype))
    }

    fn resource_places(&self, hash: u32, library: Option<&Library>) -> Vec<Transform> {
        let scripted = self
            .interiors()
            .filter(|placement| !placement.active && placement.archetype == hash)
            .map(|placement| self.transform(placement))
            .filter(|&place| !self.is_shared_place(hash, place, library));
        self.placement(hash).into_iter().chain(scripted).collect()
    }

    fn places(&self, hash: u32, library: Option<&Library>) -> Vec<Transform> {
        let game = library
            .into_iter()
            .flat_map(Library::interior_places)
            .filter(|&(interior, map, place)| {
                interior == hash
                    && !self.maps.contains(&map)
                    && !self.is_shared_place(hash, place, library)
            })
            .map(|(_, _, place)| place);
        let mut places: Vec<Transform> = Vec::new();
        for place in self.resource_places(hash, library).into_iter().chain(game) {
            if !places.iter().any(|known| known.shares_origin(place)) {
                places.push(place);
            }
        }
        places
    }

    fn is_shared_place(&self, hash: u32, place: Transform, library: Option<&Library>) -> bool {
        self.interiors()
            .any(|other| other.archetype != hash && self.transform(other).shares_origin(place))
            || library.is_some_and(|library| {
                library
                    .interior_places()
                    .any(|(interior, _, other)| interior != hash && other.shares_origin(place))
            })
    }

    fn is_removed(&self, hash: u32, library: Option<&Library>) -> bool {
        library.is_some_and(|library| {
            library
                .interior_places()
                .any(|(interior, map, _)| interior == hash && self.maps.contains(&map))
        })
    }

    fn can_appear(&self, hash: u32, library: Option<&Library>) -> bool {
        self.interiors()
            .any(|placement| placement.archetype == hash)
            || library.is_some_and(|library| {
                library
                    .interior_places()
                    .any(|(interior, _, _)| interior == hash)
            })
    }

    fn rooms(&self, issues: &mut Issues) -> Vec<(u32, Bounds)> {
        let mut extents = HashMap::new();
        for file in self.bounds.values() {
            if self
                .interiors()
                .any(|p| p.active && p.archetype == file.hash)
                && let Some(extent) =
                    load(&file.path, issues).and_then(|data| resource::extent(&data))
            {
                let known = extents.entry(file.hash).or_insert(extent);
                *known = known.join(extent);
            }
        }
        self.interiors()
            .filter(|placement| placement.active)
            .map(|placement| {
                let extent = extents
                    .get(&placement.archetype)
                    .copied()
                    .unwrap_or(Bounds::around(&[[0.; 3]]));
                let room = extent.transformed(self.transform(placement));
                (placement.archetype, room)
            })
            .collect()
    }

    fn has_bounds(&self, hash: u32) -> bool {
        self.bounds.values().any(|file| file.hash == hash)
    }

    fn is_interior(&self, hash: u32) -> bool {
        self.archetypes
            .iter()
            .any(|types| types.interiors.contains_key(&hash))
    }

    fn transform(&self, placement: &Placement) -> Transform {
        placement
            .entity
            .transform(placement.interior || self.is_interior(placement.archetype))
    }

    fn bound_transforms(
        &self,
        file: &PathAndHash,
        data: &[u8],
        library: Option<&Library>,
    ) -> Option<Vec<Transform>> {
        let known = self.is_interior(file.hash)
            || self
                .interiors()
                .any(|placement| placement.archetype == file.hash)
            || library.is_some_and(|library| library.has_interior(file.hash));
        if known {
            let transforms = self.places(file.hash, library);
            let is_unclear = transforms.is_empty()
                && self.can_appear(file.hash, library)
                && !self.is_removed(file.hash, library);
            return (!is_unclear).then_some(transforms);
        }
        let interiors = &self.archetypes[file.resource].interiors;
        let transforms: Vec<_> = interiors
            .keys()
            .filter(|&&hash| !self.has_bounds(hash))
            .flat_map(|&hash| self.places(hash, library))
            .collect();
        let belongs_inside = interiors.len() == 1 || self.manifests.contains(&file.hash);
        if transforms.is_empty()
            || !belongs_inside
            || !resource::is_near_origin(data, LOCAL_ORIGIN_DISTANCE)
        {
            return Some(vec![Transform::IDENTITY]);
        }
        if transforms
            .iter()
            .any(|transform| transform.distance() < LOCAL_ORIGIN_DISTANCE)
        {
            return None;
        }
        (interiors.len() == 1).then_some(transforms)
    }

    fn placed(&self) -> Vec<(u32, Transform)> {
        let mut placed = Vec::new();
        for placement in self.placements.iter().flatten().filter(|p| p.active) {
            let transform = self.transform(placement);
            placed.push((placement.archetype, transform));
            for children in self
                .archetypes
                .iter()
                .filter_map(|types| types.interiors.get(&placement.archetype))
            {
                placed.extend(
                    children
                        .iter()
                        .map(|(hash, entity)| (*hash, entity.transform(false).then(transform))),
                );
            }
        }
        placed
    }

    fn is_movable(&self, library: Option<&Library>, hash: u32) -> Option<bool> {
        self.archetypes
            .iter()
            .find_map(|types| types.movable.get(&hash).copied())
            .or_else(|| library?.is_movable(hash))
    }

    fn static_models(&self, library: Option<&Library>) -> BTreeMap<u32, Vec<Transform>> {
        let mut models: BTreeMap<u32, Vec<Transform>> = BTreeMap::new();
        for (hash, transform) in self.placed() {
            if self.drawables.contains_key(&hash) && self.is_movable(library, hash) == Some(false) {
                models.entry(hash).or_default().push(transform);
            }
        }
        models
    }

    fn props(&self, mut library: Option<&mut Library>, issues: &mut Issues) -> Option<Props> {
        let mut placed = Vec::new();
        let mut failure = None;
        if let Some(library) = &mut library {
            let replaced = |map, interior, shell: bool| {
                self.maps.contains(&map)
                    || self.has_bounds(interior)
                    || !shell && self.is_interior(interior)
            };
            let rooms = self.rooms(issues);
            let occupied = |interior, extent: Bounds| {
                rooms
                    .iter()
                    .any(|&(other, room)| other != interior && room.shares_space(extent))
            };
            match library.placed(replaced, occupied) {
                Ok(props) => placed = props,
                Err(error) => failure = Some(error),
            }
            let moved: BTreeSet<u32> = self
                .interiors()
                .map(|placement| placement.archetype)
                .filter(|&hash| library.has_interior(hash) && !self.has_bounds(hash))
                .collect();
            for hash in moved {
                let places = self.resource_places(hash, Some(library));
                match library.shell(hash) {
                    Ok(shell) => placed.extend(
                        places
                            .into_iter()
                            .flat_map(|place| shell.iter().map(move |part| (part.clone(), place))),
                    ),
                    Err(error) => failure = Some(error),
                }
            }
        }
        let mut custom = HashMap::new();
        for (hash, transform) in self.placed() {
            let model = match self.drawables.get(&hash) {
                None => library
                    .as_mut()
                    .and_then(|library| {
                        library
                            .model(hash)
                            .map_err(|error| failure = Some(error))
                            .ok()
                    })
                    .flatten(),
                Some(path) if self.is_movable(library.as_deref(), hash) == Some(true) => custom
                    .entry(hash)
                    .or_insert_with(|| drawable_model(path, issues))
                    .clone(),
                Some(_) => None,
            };
            placed.extend(model.map(|model| (model, transform)));
        }
        if let Some(error) = failure {
            crate::console::error!("Fog of War could not read {FILE}: {error:#}");
        }
        Props::new(placed)
    }
}

impl RawWriter {
    fn create(path: &Path) -> Result<Self> {
        let mut file = BufWriter::with_capacity(256 * 1024, File::create_new(path)?);
        file.write_all(storage::RAW)?;
        file.write_all(&[0; 4])?;
        Ok(Self {
            file,
            count: 0,
            skipped: 0,
        })
    }

    fn bound(&mut self, data: &[u8], offset: usize, transform: Transform) -> Result<Option<()>> {
        let mut triangles = Vec::new();
        let complete = resource::triangles(data, offset, transform, 0, &mut triangles);
        for triangle in triangles {
            self.write(triangle)?;
        }
        Ok(complete)
    }

    fn write(&mut self, (material, flags, vertices): Triangle) -> Result<()> {
        if !storage::opaque(material, flags) {
            return Ok(());
        }
        if self.count == MAX_MAP_TRIANGLES
            || !vertices
                .iter()
                .flatten()
                .all(|value| value.abs() <= storage::MAX_COORDINATE)
        {
            self.skipped += 1;
            return Ok(());
        }
        self.file.write_all(&[material, 0])?;
        self.file.write_all(&flags.to_le_bytes())?;
        for value in vertices.iter().flatten() {
            self.file.write_all(&value.to_le_bytes())?;
        }
        self.count += 1;
        Ok(())
    }

    fn finish(mut self) -> Result<(usize, usize)> {
        self.file.seek(std::io::SeekFrom::Start(8))?;
        self.file.write_all(&(self.count as u32).to_le_bytes())?;
        self.file.flush().context("writing map collisions")?;
        Ok((self.count, self.skipped))
    }
}

impl Issues {
    fn report(&mut self) {
        for (names, problem) in [
            (
                &mut self.protected,
                "are protected by Asset Escrow, so players stay visible through them. Ask the creator for an open .ybn and place it in fog-of-war-maps",
            ),
            (
                &mut self.unplaced,
                "belong to interiors without one clear placement, so players stay visible through their walls. Add the .ymap that places the interior to a started resource",
            ),
            (&mut self.unreadable, "could not be read"),
        ] {
            names.sort();
            names.dedup();
            if names.is_empty() {
                continue;
            }
            let shown = names.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            let more = if names.len() > 5 { ", ..." } else { "" };
            crate::console::info!(
                "^3Warning: Fog of War skipped {} map files that {problem}: {shown}{more}^7",
                names.len()
            );
        }
    }
}

#[cfg(test)]
mod tests;
