use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsString,
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, ensure};
use axum::body::Bytes;
use serde::{Deserialize, Serialize, Serializer, ser::SerializeMap};
use serde_json::{Value, json};

use crate::{resources::ResourceDefinition, scripting::manifest};

use super::{ARCHIVE_NAME, CLIENT_RESOURCE, SECTOR_SIZE, StreamHash, rpf2_header, sha1_hex};

mod ahead;
mod index;
mod links;
mod packed;
pub(crate) use packed::Asset;
#[cfg(test)]
pub(super) use packed::Content;
pub(super) use packed::snapshot_bytes;

const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESOURCE_BYTES: usize = 512 * 1024 * 1024;
const MAX_ARCHIVE_FILES: usize = 4096;
const MAX_OPEN_ARCHIVE_FILES: usize = 64;
const MAX_BUFFERED_ARCHIVE_BYTES: usize = 4 * 1024 * 1024;
const MAX_BUFFERED_FILE_BYTES: usize = 64 * 1024;
const ARCHIVE_MAPPING_THRESHOLD: usize = 128 * 1024;
const MAX_STREAM_FILES: usize = 65_536;
const MAX_DEPTH: usize = 32;
const READERS: usize = 4;

#[derive(Clone, Default)]
pub(crate) struct CustomResources {
    packages: Vec<(String, Arc<Resource>)>,
    pub(super) responses: Arc<Mutex<super::Responses>>,
    streams: BTreeMap<String, Arc<Streams>>,
    stream_revision: u64,
    stream_index_root: Option<Arc<Path>>,
    changed: Arc<Mutex<BTreeMap<String, bool>>>,
    ahead: Option<Arc<ahead::Ahead>>,
    started: bool,
}

struct Resource {
    archives: BTreeMap<String, packed::Archive>,
    configuration: super::Package,
    file_bytes: usize,
}

#[derive(Clone, Default)]
struct Streams {
    entries: BTreeMap<Box<str>, StreamFile>,
    pending_paths: BTreeMap<String, PathBuf>,
    file_bytes: usize,
}

#[derive(Clone)]
struct StreamFile {
    bytes: Asset,
    metadata: StreamMetadata,
}

#[derive(Clone, Deserialize, Serialize)]
struct StreamMetadata {
    hash: StreamHash,
    size: usize,
    header: Option<ResourceHeader>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct ResourceHeader {
    version: u32,
    virtual_pages: u32,
    physical_pages: u32,
}

pub(crate) struct Preparation<'a> {
    name: &'a str,
    definition: &'a ResourceDefinition,
    base: Option<Arc<Streams>>,
    remaining: usize,
    index_root: Option<Arc<Path>>,
    ahead: Option<Arc<ahead::Ahead>>,
}

pub(crate) struct Prepared {
    resource: Resource,
    streams: Streams,
    index: Option<IndexUpdate>,
    base: Option<Arc<Streams>>,
}

struct PreparedStreams {
    streams: Streams,
    configuration: Box<serde_json::value::RawValue>,
    remaining: usize,
    index: Option<IndexUpdate>,
}

pub(crate) struct ChangedStreams {
    streams: Streams,
    configuration: Box<serde_json::value::RawValue>,
}

struct IndexUpdate {
    location: index::Location,
    snapshot: index::Snapshot,
    assets: Vec<index::SavedAsset>,
}

impl Preparation<'_> {
    pub(crate) fn build(self) -> Result<Prepared> {
        let (resource, streams, index) = build(
            self.name,
            self.definition,
            self.base.as_deref().cloned().unwrap_or_default(),
            self.remaining,
            self.index_root.as_deref(),
            self.ahead.as_deref(),
        )
        .with_context(|| format!("could not package client resource {:?}", self.name))?;
        Ok(Prepared {
            resource,
            streams,
            index,
            base: self.base,
        })
    }
}

impl CustomResources {
    pub(crate) fn new(server_root: &Path) -> Self {
        index::remove_abandoned(server_root);
        Self {
            stream_index_root: Some(Arc::from(server_root)),
            ..Self::default()
        }
    }

    pub(crate) fn start(&mut self, name: &str, definition: &ResourceDefinition) -> Result<()> {
        let _profile = crate::startup_profile::Stage::Assets.start(name);
        match self.prepare(name, definition) {
            Some(preparation) => {
                let prepared = preparation.build()?;
                self.publish(name, prepared);
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub(crate) fn prepare<'a>(
        &self,
        name: &'a str,
        definition: &'a ResourceDefinition,
    ) -> Option<Preparation<'a>> {
        if name == CLIENT_RESOURCE || !definition.metadata.entries(b"server_only").is_empty() {
            return None;
        }
        Some(Preparation {
            name,
            definition,
            base: self.streams.get(name).cloned(),
            remaining: self.remaining(),
            index_root: self.stream_index_root.clone(),
            ahead: self.ahead.clone(),
        })
    }

    pub(crate) fn begin_startup(&mut self, resources: Vec<PathBuf>) {
        let root = self.stream_index_root.as_ref();
        self.ahead = root.map(|root| Arc::new(ahead::Ahead::start(root, resources)));
    }

    pub(crate) fn finish_startup(&mut self) {
        self.ahead = None;
        self.started = true;
        links::keep(self.streams.values());
        if let Some(root) = &self.stream_index_root {
            links::remove_unused(root, self.streams.values());
        }
    }

    pub(crate) fn read_ahead(&self, resources: Vec<(String, ResourceDefinition)>) {
        let Some(server_root) = self.stream_index_root.clone() else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("stream-reader".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    use windows_sys::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
                    };
                    SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                }
                for (name, definition) in resources {
                    let _ = prepare_streams(
                        &name,
                        &definition.root,
                        Streams::default(),
                        MAX_RESOURCE_BYTES,
                        Some(&server_root),
                        1,
                        None,
                    );
                }
            });
    }

    pub(in crate::server) fn report_changed(&self, name: &str) {
        let mut changed = self.changed.lock().unwrap_or_else(|e| e.into_inner());
        changed.entry(name.to_owned()).or_insert(true);
    }

    pub(crate) fn take_changed(&self) -> Vec<String> {
        let mut changed = self.changed.lock().unwrap_or_else(|e| e.into_inner());
        changed
            .iter_mut()
            .filter_map(|(name, fresh)| std::mem::take(fresh).then(|| name.clone()))
            .collect()
    }

    fn settle_changed(&self, name: &str) {
        let mut changed = self.changed.lock().unwrap_or_else(|e| e.into_inner());
        changed.remove(name);
    }

    pub(crate) fn read_changed(
        &self,
        name: &str,
        definition: &ResourceDefinition,
    ) -> Result<ChangedStreams> {
        let prepared = prepare_streams(
            name,
            &definition.root,
            Streams::default(),
            MAX_RESOURCE_BYTES,
            self.stream_index_root.as_deref(),
            READERS,
            None,
        )?;
        Ok(ChangedStreams {
            configuration: prepared.configuration,
            streams: prepared.streams,
        })
    }

    pub(crate) fn replace_streams(&mut self, name: &str, changed: ChangedStreams) -> bool {
        let Some((_, resource)) = self.packages.iter_mut().find(|(active, _)| active == name)
        else {
            return false;
        };
        let replaceable = self.streams.get(name).is_some_and(|current| {
            current.file_bytes == 0
                && changed.streams.file_bytes == 0
                && current
                    .entries
                    .keys()
                    .all(|file| changed.streams.entries.contains_key(file))
        });
        if !replaceable {
            return false;
        }
        *resource = Arc::new(Resource {
            archives: resource.archives.clone(),
            configuration: resource.configuration.with_streams(changed.configuration),
            file_bytes: resource.file_bytes,
        });
        let streams = Arc::new(changed.streams);
        links::keep([&streams]);
        self.streams.insert(name.to_owned(), streams);
        self.stream_revision = self.stream_revision.wrapping_add(1);
        self.responses = Arc::default();
        self.settle_changed(name);
        true
    }

    pub(crate) fn prepare_stopped<'a>(
        &self,
        name: &'a str,
        definition: &'a ResourceDefinition,
    ) -> Option<Preparation<'a>> {
        Some(Preparation {
            base: None,
            remaining: MAX_RESOURCE_BYTES,
            ..self.prepare(name, definition)?
        })
    }

    pub(crate) fn accepts(&self, name: &str, prepared: &Prepared) -> bool {
        let current = self.streams.get(name);
        let unchanged = match (&prepared.base, current) {
            (None, None) => true,
            (Some(base), Some(current)) => Arc::ptr_eq(base, current),
            _ => false,
        };
        let counted = current.map_or(0, |streams| streams.file_bytes);
        let needed = prepared.resource.file_bytes + prepared.streams.file_bytes;
        unchanged && needed <= self.remaining() + counted
    }

    pub(crate) fn publish(&mut self, name: &str, prepared: Prepared) {
        let Prepared {
            resource,
            streams,
            index,
            ..
        } = prepared;
        if let Some(IndexUpdate {
            location,
            snapshot,
            assets,
        }) = index
        {
            let _timer = crate::startup_profile::Stage::Streams.start(name);
            location.save(snapshot, assets).ok();
        }
        self.settle_changed(name);
        self.responses = Arc::default();
        self.packages.push((name.to_owned(), Arc::new(resource)));
        if !streams.entries.is_empty() {
            let streams = Arc::new(streams);
            if self.started {
                links::keep([&streams]);
            }
            self.streams.insert(name.to_owned(), streams);
        }
    }

    pub(crate) fn stop(&mut self, name: &str) {
        let previous = self.packages.len();
        self.packages.retain(|(active, _)| active != name);
        if self.packages.len() != previous {
            self.responses = Arc::default();
        }
        if self.streams.remove(name).is_some() {
            self.stream_revision = self.stream_revision.wrapping_add(1);
        }
    }

    pub(crate) fn stream_revision(&self) -> u64 {
        self.stream_revision
    }

    pub(crate) fn register_asset(&mut self, name: &str, root: &Path, path: &Path) -> Result<Value> {
        ensure!(
            !path.to_string_lossy().contains(".stream_raw"),
            "stream header sidecars cannot be registered"
        );
        let file_name = stream_name(path)?;
        let existing = self.streams.get(name);
        let duplicate = existing.and_then(|files| files.entries.get(file_name));
        let mut budget = if duplicate.is_some() {
            MAX_FILE_BYTES
        } else {
            check_stream_capacity(existing.map_or(0, |files| files.entries.len()))?;
            self.remaining()
        };
        let relative_path = path.strip_prefix(root)?;
        let file = StreamFile::read(root, path, &mut budget)?;
        if let Some(duplicate) = duplicate {
            return Ok(duplicate.metadata.cache());
        }
        let cache = file.metadata.cache();
        let streams = Arc::make_mut(self.streams.entry(name.to_owned()).or_default());
        streams.file_bytes += file.bytes.resident_bytes();
        streams
            .pending_paths
            .insert(file_name.to_owned(), relative_path.to_owned());
        streams.entries.insert(file_name.into(), file);
        self.stream_revision = self.stream_revision.wrapping_add(1);
        Ok(cache)
    }

    pub(super) fn configuration<'a>(
        &'a self,
        requested: &'a [&str],
    ) -> impl Iterator<Item = super::Package> + 'a {
        let names = (requested.len() >= 48 && self.packages.len() >= 256)
            .then(|| requested.iter().copied().collect::<HashSet<_>>());
        self.packages
            .iter()
            .filter(move |(name, _)| {
                requested.is_empty()
                    || match &names {
                        Some(names) => names.contains(name.as_str()),
                        None => requested.contains(&name.as_str()),
                    }
            })
            .map(|(_, resource)| resource.configuration.clone())
    }

    #[cfg(test)]
    pub(crate) fn archive(&self, name: &str) -> Option<Bytes> {
        let (_, resource) = self.packages.iter().find(|(active, _)| active == name)?;
        Some(resource.archives[ARCHIVE_NAME].bytes())
    }

    #[cfg(test)]
    fn download(&self, name: &str, file: &str) -> Option<Content> {
        let (asset, _) = self.download_with_hash(name, file)?;
        asset.open_blocking(file).ok()
    }

    pub(in crate::server) fn download_with_hash(
        &self,
        name: &str,
        file: &str,
    ) -> Option<(Asset, Option<&str>)> {
        if let Some((_, resource)) = self.packages.iter().find(|(active, _)| active == name)
            && let Some(archive) = resource.archives.get(file)
        {
            let hash = resource.configuration.files.get(file).map(String::as_str);
            return Some((Asset::Memory(archive.bytes()), hash));
        }
        let entry = self.streams.get(name)?.entries.get(file)?;
        let hash = (file != ARCHIVE_NAME).then(|| entry.metadata.hash.as_str());
        Some((entry.bytes.clone(), hash))
    }

    fn remaining(&self) -> usize {
        let archives = self
            .packages
            .iter()
            .map(|(_, resource)| resource.file_bytes);
        let streams = self.streams.values().map(|streams| streams.file_bytes);
        MAX_RESOURCE_BYTES - archives.chain(streams).sum::<usize>()
    }
}

fn list_streams(root: &Path) -> Result<Vec<index::Entry>> {
    let directory = root.join("stream");
    let metadata = match fs::symlink_metadata(&directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_dir(),
        "stream directory must be a real directory"
    );
    let directory = directory.canonicalize()?;
    ensure!(
        directory.starts_with(root),
        "stream directory is outside its resource"
    );
    let mut files = Vec::new();
    find_streams(root, &directory, 0, &mut 0, &mut files)?;
    Ok(files)
}

fn prepare_streams(
    name: &str,
    root: &Path,
    streams: Streams,
    budget: usize,
    index_root: Option<&Path>,
    readers: usize,
    ahead: Option<&ahead::Ahead>,
) -> Result<PreparedStreams> {
    let _timer = crate::startup_profile::Stage::Streams.start(name);
    let ready = ahead
        .filter(|_| streams.entries.is_empty())
        .and_then(|ahead| ahead.take(root));
    let files = list_streams(root)?;
    match ready.and_then(|ready| ready.accept(&files, budget)) {
        Some(prepared) => Ok(prepared),
        None => prepare_listed(root, files, streams, budget, index_root, readers),
    }
}

fn prepare_listed(
    root: &Path,
    mut files: Vec<index::Entry>,
    mut streams: Streams,
    budget: usize,
    index_root: Option<&Path>,
    readers: usize,
) -> Result<PreparedStreams> {
    let mut remaining = budget;
    files.sort();
    let folder = root.join("").into_os_string();
    let candidates: Vec<_> = files
        .iter()
        .filter(|(path, ..)| stream_extension(path))
        .map(|(path, ..)| {
            let mut candidate = OsString::with_capacity(folder.len() + path.as_os_str().len());
            candidate.push(&folder);
            candidate.push(path);
            PathBuf::from(candidate)
        })
        .collect();
    let snapshot =
        (files.len() <= index::MAX_SNAPSHOT_FILES).then(|| index::Snapshot::from_entries(files));
    let index = index_root.and_then(|server_root| index::Location::new(server_root, root));
    let mut sources = index
        .as_ref()
        .zip(snapshot.as_ref())
        .map(|(location, snapshot)| packed::Sources::new(root, location, snapshot));
    let packed = match index.as_ref().zip(snapshot.as_ref()) {
        Some((location, snapshot)) => {
            match packed::prepare(root, &candidates, location, snapshot, readers) {
                Ok(packed) => packed,
                Err(_) if snapshot.stream_size()? <= remaining as u64 => packed::Packed::new(),
                Err(error) => return Err(error),
            }
        }
        None => packed::Packed::new(),
    };
    let warm = index
        .as_ref()
        .zip(snapshot.as_ref())
        .and_then(|(location, snapshot)| location.load(snapshot).ok())
        .and_then(|assets| {
            restore_streams(root, assets, &streams, remaining, &packed, sources.as_mut()).ok()
        })
        .filter(|restored| {
            candidates.iter().all(|path| {
                stream_name(path).is_ok_and(|name| restored.configuration.contains(name))
            })
        });
    let (listed, index_update) = if let Some(RestoredStreams {
        streams: restored,
        configuration,
        remaining: budget,
        migration,
    }) = warm
    {
        streams = restored;
        remaining = budget;
        (Some(configuration), migration)
    } else if !packed.is_empty()
        && streams.entries.is_empty()
        && !index.as_ref().is_some_and(index::Location::exists)
    {
        drop(candidates);
        for (path, file) in packed {
            let name = stream_name(&path)?;
            let count = streams.entries.len();
            if let std::collections::btree_map::Entry::Vacant(slot) =
                streams.entries.entry(name.into())
            {
                check_stream_capacity(count)?;
                let size = file.bytes.resident_bytes();
                remaining = remaining
                    .checked_sub(size)
                    .context("resource file exceeds the download budget")?;
                streams.file_bytes += size;
                slot.insert(file);
            }
        }
        (None, None)
    } else {
        let save_index = packed.is_empty()
            || !streams.entries.is_empty()
            || index.as_ref().is_some_and(index::Location::exists);
        let mut configuration = BTreeSet::new();
        for path in candidates {
            let file = stream_name(&path)?;
            if configuration.contains(file) {
                continue;
            }
            stream_entry(
                root,
                &path,
                file,
                &mut streams,
                &mut remaining,
                &packed,
                sources.as_mut(),
            )?;
            configuration.insert(file.to_owned());
        }
        let assets = (save_index && index.is_some() && snapshot.is_some()).then(|| {
            std::mem::take(&mut streams.pending_paths)
                .into_iter()
                .map(|(name, path)| (path, streams.entries[name.as_str()].metadata.clone()))
                .collect()
        });
        (Some(configuration), assets)
    };
    streams.pending_paths.clear();
    let index = index
        .zip(snapshot)
        .zip(index_update)
        .map(|((location, snapshot), assets)| IndexUpdate {
            location,
            snapshot,
            assets,
        });
    let configuration =
        serde_json::value::to_raw_value(&StreamConfiguration(&streams, listed.as_ref()))?;
    Ok(PreparedStreams {
        streams,
        configuration,
        remaining,
        index,
    })
}

fn build(
    name: &str,
    definition: &ResourceDefinition,
    streams: Streams,
    budget: usize,
    index_root: Option<&Path>,
    ahead: Option<&ahead::Ahead>,
) -> Result<(Resource, Streams, Option<IndexUpdate>)> {
    let root = &definition.root;
    let readers = std::thread::available_parallelism().map_or(1, usize::from);
    let prepared = prepare_streams(name, root, streams, budget, index_root, readers, ahead)?;
    let mut remaining = prepared.remaining;
    let mut archives = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    let default = (ARCHIVE_NAME.to_owned(), default_files(definition)?);
    let sets = manifest::file_sets(name, root, &definition.metadata)?;
    for (file, paths) in sets.into_iter().chain([default]) {
        ensure!(paths.len() <= MAX_ARCHIVE_FILES, "too many archive files");
        let archive = package_files(name, definition, paths, &mut remaining)?;
        hashes.insert(file.clone(), sha1_hex(&archive));
        archives.insert(
            file,
            packed::Archive::new(archive, ARCHIVE_MAPPING_THRESHOLD),
        );
    }

    Ok((
        Resource {
            archives,
            configuration: super::Package::new(name, hashes, prepared.configuration),
            file_bytes: prepared.remaining - remaining,
        },
        prepared.streams,
        prepared.index,
    ))
}

fn manifest_name(definition: &ResourceDefinition) -> &'static str {
    if definition.metadata.entries(b"is_cfxv2").is_empty() {
        "__resource.lua"
    } else {
        "fxmanifest.lua"
    }
}

fn default_files(definition: &ResourceDefinition) -> Result<BTreeSet<PathBuf>> {
    let client_files = [
        b"file".as_slice(),
        b"client_script",
        b"shared_script",
        b"map",
    ];
    let mut paths = BTreeSet::from([PathBuf::from(manifest_name(definition))]);
    for key in client_files {
        for pattern in definition.metadata.entries(key) {
            let pattern = str::from_utf8(pattern).context("invalid client resource path")?;
            if !pattern.starts_with('@') {
                paths.extend(manifest::file_paths(&definition.root, pattern)?);
                ensure!(paths.len() <= MAX_ARCHIVE_FILES, "too many archive files");
            }
        }
    }
    paths.retain(|path| !path.starts_with("stream") || !stream_extension(path));
    Ok(paths)
}

fn package_files(
    name: &str,
    definition: &ResourceDefinition,
    paths: BTreeSet<PathBuf>,
    remaining: &mut usize,
) -> Result<Bytes> {
    let root = &definition.root;
    let manifest = manifest_name(definition);
    let mut files = BTreeMap::new();
    let mut buffer_budget = MAX_BUFFERED_ARCHIVE_BYTES;
    for path in paths {
        ensure!(
            path.components().count() <= MAX_DEPTH,
            "archive path is too deep"
        );
        let filename = path
            .to_str()
            .context("invalid archive path")?
            .replace('\\', "/");
        let path = root.join(path);
        let file = match checked_open(root, &path) {
            Ok(file) => file,
            Err(error)
                if filename != manifest
                    && error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == ErrorKind::NotFound)
                    && missing_archive_file(root, &path) =>
            {
                crate::console::info!("Warning: {name} skipped missing file {filename}");
                continue;
            }
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= MAX_FILE_BYTES.min(*remaining) as u64,
            "invalid or oversized resource file {filename}"
        );
        let size = metadata.len() as usize;
        *remaining -= size;
        let source = if files.len() < MAX_OPEN_ARCHIVE_FILES {
            ArchiveSource::Open(file)
        } else if size <= buffer_budget.min(MAX_BUFFERED_FILE_BYTES) {
            let mut bytes = vec![0; size].into_boxed_slice();
            read_archive_file(file, &filename, &mut bytes)?;
            buffer_budget -= size;
            ArchiveSource::Buffered(bytes)
        } else {
            ArchiveSource::Reopen(path)
        };
        files.insert(filename, (source, size));
    }
    read_archive(root, files)
}

enum ArchiveSource {
    Open(fs::File),
    Buffered(Box<[u8]>),
    Reopen(PathBuf),
}

fn read_archive_file(mut file: fs::File, name: &str, bytes: &mut [u8]) -> Result<()> {
    file.read_exact(bytes)
        .with_context(|| format!("reading archive file {name}"))?;
    ensure!(
        file.read(&mut [0])? == 0,
        "archive file changed size: {name}"
    );
    Ok(())
}

fn read_archive(root: &Path, files: BTreeMap<String, (ArchiveSource, usize)>) -> Result<Bytes> {
    let mut archive = rpf2_header(files.iter().map(|(name, (_, size))| (name.as_str(), *size)));
    for (name, (source, size)) in files {
        let offset = archive.len();
        let end = offset + size;
        archive.resize(end.next_multiple_of(SECTOR_SIZE), 0);
        let destination = &mut archive[offset..end];
        match source {
            ArchiveSource::Buffered(bytes) => destination.copy_from_slice(&bytes),
            ArchiveSource::Open(file) => read_archive_file(file, &name, destination)?,
            ArchiveSource::Reopen(path) => {
                read_archive_file(checked_open(root, &path)?, &name, destination)?;
            }
        }
    }
    Ok(archive.into())
}

struct RestoredStreams {
    streams: Streams,
    configuration: BTreeSet<String>,
    remaining: usize,
    migration: Option<Vec<index::SavedAsset>>,
}

fn restore_streams(
    root: &Path,
    assets: Vec<index::CachedAsset>,
    startup: &Streams,
    mut remaining: usize,
    packed: &packed::Packed,
    mut sources: Option<&mut packed::Sources<'_>>,
) -> Result<RestoredStreams> {
    let mut streams = startup.clone();
    let mut configuration = BTreeSet::new();
    let migrate = assets
        .iter()
        .any(|asset| matches!(asset, index::CachedAsset::Path(_)));
    let mut migration = migrate.then(|| Vec::with_capacity(assets.len()));
    for asset in assets {
        let (relative_path, saved_metadata) = match asset {
            index::CachedAsset::Saved((path, metadata)) => (path, Some(metadata)),
            index::CachedAsset::Path(path) => (path, None),
        };
        ensure!(
            relative_path.is_relative(),
            "stream cache path must be relative"
        );
        let path = root.join(&relative_path);
        let name = stream_name(&path)?;
        let metadata = if let Some(file) = streams.entries.get(name) {
            match saved_metadata {
                Some(metadata) => metadata,
                None if streams.pending_paths.get(name) == Some(&relative_path) => {
                    file.metadata.clone()
                }
                None => {
                    let mut budget = MAX_FILE_BYTES;
                    StreamFile::read(root, &path, &mut budget)?.metadata
                }
            }
        } else {
            check_stream_capacity(streams.entries.len())?;
            let sources = sources
                .as_deref_mut()
                .filter(|sources| sources.lists(&relative_path));
            let file = match (packed.get(relative_path.as_path()), saved_metadata, sources) {
                (Some(file), ..) => file.claim(&mut remaining)?,
                (_, Some(metadata), Some(sources)) => sources.file(&relative_path, metadata)?,
                (_, Some(metadata), None) => StreamFile {
                    bytes: Asset::Memory(packed::snapshot_bytes(
                        checked_read(root, &path, &mut remaining)?.into(),
                    )),
                    metadata,
                },
                (_, None, sources) => StreamFile::prepare(root, &path, &mut remaining, sources)?,
            };
            let metadata = file.metadata.clone();
            streams.file_bytes += file.bytes.resident_bytes();
            if migrate {
                streams
                    .pending_paths
                    .insert(name.to_owned(), relative_path.clone());
            }
            streams.entries.insert(name.into(), file);
            metadata
        };
        configuration.insert(name.to_owned());
        if let Some(migration) = &mut migration {
            migration.push((relative_path, metadata));
        }
    }
    Ok(RestoredStreams {
        streams,
        configuration,
        remaining,
        migration,
    })
}

fn stream_entry<'a>(
    root: &Path,
    path: &Path,
    name: &str,
    streams: &'a mut Streams,
    remaining: &mut usize,
    packed: &packed::Packed,
    sources: Option<&mut packed::Sources<'_>>,
) -> Result<&'a StreamFile> {
    let count = streams.entries.len();
    match streams.entries.entry(name.into()) {
        std::collections::btree_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
        std::collections::btree_map::Entry::Vacant(entry) => {
            check_stream_capacity(count)?;
            let relative_path = path.strip_prefix(root)?;
            let file = match packed.get(relative_path) {
                Some(file) => file.claim(remaining)?,
                None => StreamFile::prepare(root, path, remaining, sources)?,
            };
            streams.file_bytes += file.bytes.resident_bytes();
            streams
                .pending_paths
                .insert(name.to_owned(), relative_path.to_owned());
            Ok(entry.insert(file))
        }
    }
}

fn find_streams(
    root: &Path,
    directory: &Path,
    depth: usize,
    streams: &mut usize,
    files: &mut Vec<index::Entry>,
) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "stream path is too deep");
    let relative = directory.strip_prefix(root)?;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name();
        if kind.is_dir() {
            if name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            find_streams(root, &directory.join(name), depth + 1, streams, files)?;
        } else if is_sidecar(name.as_ref()) && (kind.is_file() || kind.is_symlink()) {
            if files.len() <= index::MAX_SNAPSHOT_FILES {
                let header = read_sidecar(root, &directory.join(&name))?;
                files.push((
                    relative.join(name),
                    header.len() as u64,
                    index::Stamp::Header(header),
                ));
            }
        } else if kind.is_file() {
            let stream = stream_extension(name.as_ref());
            if stream {
                check_stream_capacity(*streams)?;
                *streams += 1;
            }
            if stream || files.len() <= index::MAX_SNAPSHOT_FILES {
                let metadata = entry.metadata()?;
                files.push((
                    relative.join(name),
                    metadata.len(),
                    index::Stamp::Modified(metadata.modified()?),
                ));
            }
        }
    }
    Ok(())
}

fn is_sidecar(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"stream_raw"))
}

fn read_sidecar(root: &Path, path: &Path) -> Result<Vec<u8>> {
    let mut header = Vec::new();
    checked_open(root, path)?
        .take(16)
        .read_to_end(&mut header)?;
    Ok(header)
}

fn check_stream_capacity(count: usize) -> Result<()> {
    ensure!(
        count < MAX_STREAM_FILES,
        "stream file limit exceeded ({MAX_STREAM_FILES} per resource)"
    );
    Ok(())
}

fn stream_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "ydd"
                    | "ytd"
                    | "ymt"
                    | "yft"
                    | "ydr"
                    | "ybn"
                    | "ycd"
                    | "ytyp"
                    | "ymap"
                    | "ymf"
                    | "ypt"
            )
        })
}

fn stream_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .context("invalid stream file name")
}

fn missing_archive_file(root: &Path, path: &Path) -> bool {
    for ancestor in path.ancestors() {
        match ancestor.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Ok(metadata) if ancestor != path && metadata.is_dir() => {
                return ancestor
                    .canonicalize()
                    .is_ok_and(|dir| dir.starts_with(root));
            }
            _ => return false,
        }
    }
    false
}

fn checked_open(root: &Path, path: &Path) -> Result<fs::File> {
    crate::contained_file::open(root, path)
        .with_context(|| format!("could not resolve {}", path.display()))?
        .context("not a regular file inside its resource")
}

fn checked_read(root: &Path, path: &Path, remaining: &mut usize) -> Result<Vec<u8>> {
    let limit = MAX_FILE_BYTES.min(*remaining);
    let file = checked_open(root, path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit as u64,
        "invalid or oversized resource file {}",
        path.display()
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "resource file exceeds the download budget"
    );
    *remaining -= bytes.len();
    Ok(bytes)
}

impl StreamFile {
    fn claim(&self, remaining: &mut usize) -> Result<Self> {
        *remaining = remaining
            .checked_sub(self.bytes.resident_bytes())
            .context("resource file exceeds the download budget")?;
        Ok(self.clone())
    }

    fn prepare(
        root: &Path,
        path: &Path,
        budget: &mut usize,
        sources: Option<&mut packed::Sources<'_>>,
    ) -> Result<Self> {
        let Some(sources) = sources else {
            return Self::read(root, path, budget);
        };
        let mut limit = MAX_FILE_BYTES;
        let bytes = checked_read(root, path, &mut limit)?;
        let metadata = StreamMetadata::read(root, path, &bytes)?;
        sources.file(path.strip_prefix(root)?, metadata)
    }

    fn read(root: &Path, path: &Path, budget: &mut usize) -> Result<Self> {
        let bytes = checked_read(root, path, budget)?;
        Ok(Self {
            metadata: StreamMetadata::read(root, path, &bytes)?,
            bytes: Asset::Memory(packed::snapshot_bytes(bytes.into())),
        })
    }
}

impl StreamMetadata {
    fn read(root: &Path, path: &Path, bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            hash: StreamHash::of(bytes),
            size: bytes.len(),
            header: Self::header(root, path, bytes)?,
        })
    }

    fn header(root: &Path, path: &Path, bytes: &[u8]) -> Result<Option<ResourceHeader>> {
        let mut raw_path = OsString::from(path.as_os_str());
        raw_path.push(".stream_raw");
        let raw_path = Path::new(&raw_path);
        let header = match fs::symlink_metadata(raw_path) {
            Ok(_) => ResourceHeader::parse(&read_sidecar(root, raw_path)?)?,
            Err(error) if error.kind() == ErrorKind::NotFound => ResourceHeader::parse(bytes)?,
            Err(error) => return Err(error.into()),
        };
        Ok(header)
    }

    fn cache(&self) -> Value {
        json!({
            "hash": &self.hash,
            "isResource": self.header.is_some(),
            "rscPagesPhysical": self.header.map_or(0, |header| header.physical_pages),
            "rscPagesVirtual": self.header.map_or(0, |header| header.virtual_pages),
            "rscVersion": self.header.map_or(0, |header| header.version),
            "size": self.size,
        })
    }
}

struct StreamConfiguration<'a>(&'a Streams, Option<&'a BTreeSet<String>>);

impl Serialize for StreamConfiguration<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let entries = &self.0.entries;
        let mut map =
            serializer.serialize_map(Some(self.1.map_or(entries.len(), BTreeSet::len)))?;
        if let Some(names) = self.1 {
            for name in names {
                map.serialize_entry(name, &StreamDescription(&entries[name.as_str()].metadata))?;
            }
        } else {
            for (name, file) in entries {
                map.serialize_entry(name, &StreamDescription(&file.metadata))?;
            }
        }
        map.end()
    }
}

struct StreamDescription<'a>(&'a StreamMetadata);

impl Serialize for StreamDescription<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let metadata = self.0;
        let mut map = serializer.serialize_map(None)?;
        if metadata.header.is_some() {
            map.serialize_entry("e", &false)?;
        }
        map.serialize_entry("hash", &metadata.hash)?;
        map.serialize_entry("rscFlags", &metadata.size)?;
        if let Some(header) = metadata.header {
            map.serialize_entry("rscPagesPhysical", &header.physical_pages)?;
            map.serialize_entry("rscPagesVirtual", &header.virtual_pages)?;
        }
        map.serialize_entry(
            "rscVersion",
            &metadata.header.map_or(0, |header| header.version),
        )?;
        map.serialize_entry("size", &metadata.size)?;
        map.end()
    }
}

impl ResourceHeader {
    fn parse(bytes: &[u8]) -> Result<Option<Self>> {
        let Some(magic @ (b"RSC7" | b"RSC8" | b"RSC\x05")) = bytes.first_chunk::<4>() else {
            return Ok(None);
        };
        let data = bytes.get(..16).context("truncated resource header")?;
        let fields = data.as_chunks::<4>().0;
        let version = u32::from_le_bytes(fields[1]);
        Ok(Some(Self {
            version,
            virtual_pages: u32::from_le_bytes(fields[2]),
            physical_pages: if magic == b"RSC\x05" {
                version
            } else {
                u32::from_le_bytes(fields[3])
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::ResourceCatalog;

    #[test]
    fn refuses_outside_paths_and_oversized_registrations() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("assets");
        fs::create_dir(&root)?;
        let root = root.canonicalize()?;
        let outside = root.join("../outside.data");
        fs::write(&outside, b"outside")?;
        let oversized = root.join("large.data");
        fs::File::create(&oversized)?.set_len(MAX_FILE_BYTES as u64 + 1)?;
        let mut custom = CustomResources::default();
        assert!(custom.register_asset("assets", &root, &outside).is_err());
        assert!(custom.register_asset("assets", &root, &oversized).is_err());
        assert_eq!(custom.stream_revision(), 0);
        assert!(custom.download("assets", "outside.data").is_none());
        assert!(custom.download("assets", "large.data").is_none());
        Ok(())
    }

    #[tokio::test]
    async fn streams_particles_and_skips_dot_directories_across_restarts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("effects");
        let stream = root.join("stream");
        fs::create_dir_all(stream.join("nested/.hidden"))?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        let particle = b"RSC7\xa5\0\0\0\x02\0\0\0\x03\0\0\0spark.ypt";
        fs::write(stream.join("nested/spark.ypt"), particle)?;
        fs::write(stream.join("nested/.hidden/inside.ytd"), b"hidden")?;
        fs::write(stream.join("base.ytd"), b"base")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("effects").unwrap();
        for expected in [b"base".as_slice(), b"base", b"edited"] {
            if expected == b"edited" {
                fs::write(stream.join("base.ytd"), expected)?;
            }
            let mut custom = CustomResources::new(directory.path());
            custom.start("effects", definition)?;
            let config = serde_json::to_value(custom.configuration(&[]).next().unwrap())?;
            let files = config["streamFiles"].as_object().unwrap();
            assert_eq!(files.len(), 2);
            assert!(custom.download("effects", "inside.ytd").is_none());
            for (name, bytes) in [("base.ytd", expected), ("spark.ypt", particle.as_slice())] {
                assert_eq!(files[name]["hash"], sha1_hex(bytes));
                assert_eq!(files[name]["size"], bytes.len());
                let download = custom.download("effects", name).unwrap();
                assert_eq!(download.bytes().await?.as_ref(), bytes);
            }
        }
        Ok(())
    }

    #[test]
    fn maps_rebuild_indexes_missing_map_files() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("interior");
        let stream = root.join("stream");
        fs::create_dir_all(&stream)?;
        fs::write(root.join("__resource.lua"), "this_is_a_map 'yes'")?;
        fs::write(stream.join("station.ymap"), b"map")?;
        fs::write(stream.join("_manifest.ymf"), b"manifest")?;
        fs::write(stream.join("station.ydr"), b"model")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("interior").unwrap();
        let mut paths = Vec::new();
        find_streams(
            &definition.root,
            &definition.root.join("stream"),
            0,
            &mut 0,
            &mut paths,
        )?;
        paths.sort();
        let snapshot = || index::Snapshot::from_entries(paths.clone());
        let location = index::Location::new(directory.path(), &definition.root).unwrap();
        let model = PathBuf::from("stream/station.ydr");
        let metadata =
            StreamMetadata::read(&definition.root, &definition.root.join(&model), b"model")?;
        location.save(snapshot(), vec![(model, metadata)])?;
        assert_eq!(location.load(&snapshot())?.len(), 1);
        for _ in 0..2 {
            let mut custom = CustomResources::new(directory.path());
            custom.start("interior", definition)?;
            assert!(custom.download("interior", "station.ymap").is_some());
            assert!(custom.download("interior", "_manifest.ymf").is_some());
            assert_eq!(location.load(&snapshot())?.len(), 3);
        }
        Ok(())
    }

    #[test]
    fn migrating_duplicate_names_preserves_the_registered_file_and_each_source_hash() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let root = directory.path().canonicalize()?;
        fs::create_dir(root.join("stream"))?;
        let first = PathBuf::from("model.ydr");
        let second = PathBuf::from("stream/model.ydr");
        fs::write(root.join(&first), b"registered")?;
        fs::write(root.join(&second), b"discovered")?;
        let mut custom = CustomResources::default();
        custom.register_asset("assets", &root, &root.join(&first))?;
        let restored = restore_streams(
            &root,
            vec![
                index::CachedAsset::Path(first.clone()),
                index::CachedAsset::Path(second.clone()),
            ],
            &custom.streams["assets"],
            0,
            &packed::Packed::new(),
            None,
        )?;
        let migrated = restored.migration.unwrap();
        assert_eq!(migrated.len(), 2);
        assert_eq!(migrated[0].0, first);
        assert_eq!(migrated[0].1.hash.as_str(), sha1_hex(b"registered"));
        assert_eq!(migrated[1].0, second);
        assert_eq!(migrated[1].1.hash.as_str(), sha1_hex(b"discovered"));
        assert_eq!(
            restored.streams.entries["model.ydr"].metadata.hash.as_str(),
            sha1_hex(b"registered")
        );
        Ok(())
    }

    #[test]
    fn stream_limit_applies_before_adding_the_next_entry() {
        assert!(check_stream_capacity(MAX_STREAM_FILES - 1).is_ok());
        assert!(check_stream_capacity(MAX_STREAM_FILES).is_err());
    }

    #[test]
    fn large_clothing_catalog_uses_the_pack_table_on_cold_and_warm_start() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("clothes");
        let stream = root.join("stream");
        fs::create_dir_all(&stream)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        let count = 16_385;
        for id in 0..count {
            fs::write(stream.join(format!("{id}.ytd")), b"texture")?;
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("clothes").unwrap();
        for _ in 0..2 {
            let mut custom = CustomResources::new(directory.path());
            custom.start("clothes", definition)?;
            assert_eq!(custom.streams["clothes"].entries.len(), count);
            assert!(custom.streams["clothes"].pending_paths.is_empty());
            assert!(custom.download("clothes", "16384.ytd").is_some());
            let index = index::Location::new(directory.path(), &definition.root).unwrap();
            let path = index.pack_path()?;
            assert!(path.is_file());
            assert!(!path.with_extension("").exists());
        }
        Ok(())
    }

    #[tokio::test]
    async fn large_streams_survive_restarts_and_never_mix_old_and_new_contents() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("clothes");
        let stream = root.join("stream");
        fs::create_dir_all(stream.join("a"))?;
        fs::create_dir_all(stream.join("b"))?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        fs::File::create(stream.join("bulk.ytd"))?.set_len(32 * 1024 * 1024)?;
        let selected = stream.join("a/duplicate.ytd");
        fs::write(&selected, b"first")?;
        fs::write(stream.join("b/duplicate.ytd"), b"second")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("clothes").unwrap();
        let start = || -> Result<CustomResources> {
            let mut custom = CustomResources::new(directory.path());
            custom.start("clothes", definition)?;
            Ok(custom)
        };
        let first = start()?;
        assert_eq!(first.streams["clothes"].file_bytes, 0);
        let warm = start()?;
        assert_eq!(warm.streams["clothes"].entries.len(), 2);
        let cold_config = serde_json::to_value(first.configuration(&[]).next().unwrap())?;
        let warm_config = serde_json::to_value(warm.configuration(&[]).next().unwrap())?;
        assert_eq!(cold_config, warm_config);
        let files = cold_config["streamFiles"].as_object().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files["duplicate.ytd"]["hash"], sha1_hex(b"first"));
        assert_eq!(files["bulk.ytd"]["size"], 32 * 1024 * 1024);
        let original = warm.download("clothes", "duplicate.ytd").unwrap();
        assert_eq!(original.bytes().await?.as_ref(), b"first");
        fs::write(selected, b"new contents")?;
        assert!(warm.download("clothes", "duplicate.ytd").is_none());
        let rebuilt = start()?;
        assert_eq!(
            rebuilt
                .download("clothes", "duplicate.ytd")
                .unwrap()
                .bytes()
                .await?
                .as_ref(),
            b"new contents"
        );
        let bulk = rebuilt.download("clothes", "bulk.ytd").unwrap().response();
        assert_eq!(
            bulk.headers()[axum::http::header::CONTENT_LENGTH],
            "33554432"
        );
        Ok(())
    }

    #[test]
    fn changed_streams_replace_the_old_ones_without_touching_the_scripts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("clothes");
        let stream = root.join("stream");
        fs::create_dir_all(&stream)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nclient_script 'client.lua'",
        )?;
        fs::write(root.join("client.lua"), "old()")?;
        fs::File::create(stream.join("bulk.ytd"))?.set_len(32 * 1024 * 1024)?;
        fs::write(stream.join("shirt.ytd"), b"old")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("clothes").unwrap();
        let mut custom = CustomResources::new(directory.path());
        custom.start("clothes", definition)?;
        let archive = custom.archive("clothes").unwrap();
        fs::write(root.join("client.lua"), "new()")?;
        fs::write(stream.join("shirt.ytd"), b"changed")?;
        fs::write(stream.join("hat.ytd"), b"hat")?;

        for _ in 0..2 {
            custom.report_changed("clothes");
        }
        assert_eq!(custom.take_changed(), ["clothes"]);
        custom.report_changed("clothes");
        assert!(custom.take_changed().is_empty());

        let revision = custom.stream_revision();
        let changed = custom.read_changed("clothes", definition)?;
        assert!(custom.replace_streams("clothes", changed));
        assert_ne!(custom.stream_revision(), revision);
        let config = serde_json::to_value(custom.configuration(&[]).next().unwrap())?;
        assert_eq!(config["streamFiles"].as_object().unwrap().len(), 3);
        assert_eq!(
            config["streamFiles"]["shirt.ytd"]["hash"],
            sha1_hex(b"changed")
        );
        assert_eq!(config["files"][ARCHIVE_NAME], sha1_hex(&archive));
        assert_eq!(custom.archive("clothes").unwrap(), archive);
        custom.report_changed("clothes");
        assert_eq!(custom.take_changed(), ["clothes"]);

        fs::remove_file(stream.join("shirt.ytd"))?;
        let changed = custom.read_changed("clothes", definition)?;
        assert!(!custom.replace_streams("clothes", changed));
        Ok(())
    }

    #[tokio::test]
    async fn replaced_and_deleted_streams_stay_available_until_a_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("assets");
        fs::create_dir_all(root.join("stream"))?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        let stream = root.join("stream");
        let names = ["deleted.ydr", "longer.ydr", "same_size.ydr"];
        for name in names {
            fs::write(stream.join(name), format!("old {name}"))?;
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("assets").unwrap();
        let mut custom = CustomResources::new(directory.path());
        for _ in 0..2 {
            custom.start("assets", definition)?;
            let streams = &custom.streams["assets"];
            assert!(streams.pending_paths.is_empty());
            assert_eq!(streams.file_bytes, 0);
            links::link_streams(streams)?;
            custom.stop("assets");
        }
        custom.start("assets", definition)?;
        let links = index::Location::new(directory.path(), &definition.root)
            .unwrap()
            .links();
        let count = || fs::read_dir(&links).map(Iterator::count);
        assert_eq!(count()?, names.len() + 1);

        fs::remove_file(stream.join("deleted.ydr"))?;
        for (name, contents) in [
            ("longer.ydr", "a much longer file"),
            ("same_size.ydr", "new same_size.ydr"),
        ] {
            let upload = root.join("upload");
            fs::write(&upload, contents)?;
            fs::File::options()
                .write(true)
                .open(&upload)?
                .set_modified(std::time::SystemTime::UNIX_EPOCH)?;
            fs::rename(upload, stream.join(name))?;
        }
        for name in names {
            let (asset, hash) = custom.download_with_hash("assets", name).unwrap();
            let bytes = asset.open_blocking(name)?.bytes().await?;
            assert_eq!(bytes, format!("old {name}"));
            assert_eq!(hash, Some(sha1_hex(&bytes).as_str()));
        }

        custom.stop("assets");
        custom.start("assets", definition)?;
        links::link_streams(&custom.streams["assets"])?;
        assert_eq!(count()?, names.len());
        let same_size = stream.join("same_size.ydr");
        fs::write(&same_size, "NEW same_size.ydr")?;
        assert!(custom.download("assets", "same_size.ydr").is_none());
        assert!(custom.download("assets", "deleted.ydr").is_none());
        let longer = custom.download("assets", "longer.ydr").unwrap();
        assert_eq!(longer.bytes().await?.as_ref(), b"a much longer file");
        Ok(())
    }

    #[tokio::test]
    async fn archive_download_keeps_the_started_snapshot_after_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("assets");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nfile 'data.bin'",
        )?;
        let path = root.join("data.bin");
        fs::write(&path, vec![7; 2 * 1024 * 1024])?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("assets").unwrap();
        let mut custom = CustomResources::new(directory.path());
        custom.start("assets", definition)?;
        let (original, hash) =
            super::super::download_with_hash("assets", ARCHIVE_NAME, false, &custom).unwrap();
        let original = original.open_blocking(ARCHIVE_NAME)?;
        let hash = hash.unwrap().to_owned();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(axum::http::header::RANGE, "bytes=0-3".parse()?);
        headers.insert(
            axum::http::header::IF_RANGE,
            format!(r#""{hash}""#).parse()?,
        );
        let response = original.clone().serve(&headers, Some(&hash));
        assert_eq!(response.status(), 206);
        assert_eq!(axum::body::to_bytes(response.into_body(), 4).await?, "RPF2");
        fs::write(&path, b"changed")?;
        custom.start("assets", definition)?;
        let (first, validator) =
            super::super::download_with_hash("assets", ARCHIVE_NAME, false, &custom).unwrap();
        assert_eq!(validator, Some(hash.as_str()));
        let first = first.open_blocking(ARCHIVE_NAME)?;
        assert_eq!(sha1_hex(&first.bytes().await?), hash);
        custom.stop("assets");
        custom.start("assets", definition)?;
        let (current, validator) =
            super::super::download_with_hash("assets", ARCHIVE_NAME, false, &custom).unwrap();
        assert!(current.resident_bytes() < 1024 * 1024);
        assert_ne!(validator.unwrap(), hash);
        let current = current.open_blocking(ARCHIVE_NAME)?;
        assert_eq!(current.serve(&headers, validator).status(), 200);
        assert_eq!(sha1_hex(&original.bytes().await?), hash);
        Ok(())
    }

    #[test]
    fn mixed_archive_sources_respect_both_budgets_and_match_rpf_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("assets");
        fs::create_dir_all(root.join("ui"))?;
        let manifest = b"fx_version 'cerulean'\ngame 'gta5'\nfiles { 'ui/*.bin' }";
        fs::write(root.join("fxmanifest.lua"), manifest)?;
        let mut expected = BTreeMap::from([(String::from("fxmanifest.lua"), manifest.to_vec())]);
        let sizes = std::iter::repeat_n(3, MAX_OPEN_ARCHIVE_FILES - 1)
            .chain([0, MAX_BUFFERED_FILE_BYTES + 1])
            .chain(std::iter::repeat_n(
                MAX_BUFFERED_FILE_BYTES,
                MAX_BUFFERED_ARCHIVE_BYTES / MAX_BUFFERED_FILE_BYTES,
            ))
            .chain([1, SECTOR_SIZE + 1]);
        for (index, size) in sizes.enumerate() {
            let name = format!("ui/{index:04}.bin");
            let bytes = vec![index as u8; size];
            fs::write(root.join(&name), &bytes)?;
            expected.insert(name, bytes);
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("assets").unwrap();
        let budget = expected.values().map(Vec::len).sum();
        let (archive, hash) = super::super::package(expected);
        let package = |limit| build("assets", definition, Streams::default(), limit, None, None);
        assert!(package(budget - 1).is_err());
        let (resource, _, _) = package(budget)?;
        assert_eq!(resource.file_bytes, budget);
        assert_eq!(resource.archives[ARCHIVE_NAME].bytes(), archive);
        assert_eq!(resource.configuration.files[ARCHIVE_NAME], hash);
        Ok(())
    }

    #[test]
    fn archive_reads_are_exact_and_keep_sector_padding() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let mut files = BTreeMap::new();
        let mut reference = BTreeMap::new();
        for (i, size) in [0, 3, SECTOR_SIZE, SECTOR_SIZE + 1].into_iter().enumerate() {
            let name = format!("ui/{i}.bin");
            let data = vec![i as u8; size];
            let path = temp.path().join(i.to_string());
            fs::write(&path, &data)?;
            let source = if i % 2 == 0 {
                ArchiveSource::Open(fs::File::open(path)?)
            } else {
                ArchiveSource::Reopen(path)
            };
            files.insert(name.clone(), (source, size));
            reference.insert(name, data);
        }
        assert_eq!(
            read_archive(&root, files)?,
            super::super::package(reference).0
        );
        for planned in [2, 4] {
            let file = fs::File::open(temp.path().join("1"))?;
            assert!(
                read_archive(
                    &root,
                    BTreeMap::from([("a".into(), (ArchiveSource::Open(file), planned))])
                )
                .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn large_filters_keep_package_order_and_stop_at_the_first_empty_name() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("demo");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\n",
        )?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut custom = CustomResources::default();
        let definition = catalog.resource("demo").unwrap();
        for index in 0..256 {
            custom.start(&format!("asset{index:02}"), definition)?;
        }
        let mut mappings = crate::config::FileServers::default();
        mappings.add("asset0[34]", "https://cdn.invalid")?;
        let requested = "asset60;asset05;asset60;Asset08;asset03;asset10;asset20;asset04";
        let small = format!("{requested};missing;;asset01");
        let large = format!("{requested}{};;asset01", ";missing".repeat(40));
        let snapshot = custom.clone();
        let body = |resources: &CustomResources, filter: &str| {
            super::super::configuration_body("local", Some(filter), false, resources, &mappings)
        };
        let original = body(&custom, &large);
        assert_eq!(original, body(&custom, &small));
        let names = |bytes: &Bytes| -> Result<Vec<String>> {
            let config = serde_json::from_slice::<Value>(bytes)?;
            let mut names = Vec::new();
            for entry in config["resources"].as_array().unwrap() {
                let name = entry["name"].as_str().unwrap();
                let expected =
                    matches!(name, "asset03" | "asset04").then_some("https://cdn.invalid");
                assert_eq!(entry["fileServer"].as_str(), expected);
                names.push(name.to_owned());
            }
            Ok(names)
        };
        assert_eq!(
            names(&original)?,
            [
                "asset03", "asset04", "asset05", "asset10", "asset20", "asset60"
            ]
        );
        custom.stop("asset03");
        custom.start("asset03", definition)?;
        let restarted = body(&custom, &large);
        assert_eq!(restarted, body(&custom, &small));
        assert_eq!(
            names(&restarted)?,
            [
                "asset04", "asset05", "asset10", "asset20", "asset60", "asset03"
            ]
        );
        assert_eq!(original, body(&snapshot, &large));
        Ok(())
    }

    #[test]
    fn configuration_cache_tracks_packages_filters_and_file_servers() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("demo");
        fs::create_dir(&root)?;
        fs::write(root.join("fxmanifest.lua"), "game 'gta5'")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut custom = CustomResources::new(directory.path());
        let mut mappings = crate::config::FileServers::default();
        let body = |custom: &CustomResources,
                    filter: Option<&str>,
                    mappings: &crate::config::FileServers| {
            let raw = super::super::configuration_body("local", filter, false, custom, mappings);
            let fresh = super::super::configuration("local", filter, false, custom, mappings);
            assert_eq!(
                raw,
                format!("{}\r\n", serde_json::to_string(&fresh).unwrap())
            );
            raw
        };
        custom.start("demo", catalog.resource("demo").unwrap())?;
        let full = body(&custom, None, &mappings);
        let single = body(&custom, Some("demo"), &mappings);
        assert_eq!(full.as_ptr(), body(&custom, Some(""), &mappings).as_ptr());
        assert_eq!(
            single.as_ptr(),
            body(&custom, Some("demo"), &mappings).as_ptr()
        );
        assert_ne!(full, body(&custom, Some("other"), &mappings));
        mappings.add("demo", "https://cdn.invalid")?;
        assert_ne!(full, body(&custom, None, &mappings));
        mappings.remove("demo");
        let snapshot = custom.clone();
        custom.stop("demo");
        assert_ne!(single, body(&custom, Some("demo"), &mappings));
        assert_eq!(single, body(&snapshot, Some("demo"), &mappings));
        Ok(())
    }

    #[tokio::test]
    async fn packages_client_scripts_without_streamed_assets() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("client_scripts");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nclient_script 'main.lua'",
        )?;
        fs::write(root.join("main.lua"), "return 'client-script-probe'")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut custom = CustomResources::default();
        custom.start(
            "client_scripts",
            catalog.resource("client_scripts").unwrap(),
        )?;
        let config = serde_json::to_value(custom.configuration(&[]).next().unwrap())?;
        assert_eq!(config["name"], "client_scripts");
        assert_eq!(config["streamFiles"], json!({}));
        let archive = custom
            .download("client_scripts", ARCHIVE_NAME)
            .unwrap()
            .bytes()
            .await?;
        assert!(
            archive
                .windows(b"client-script-probe".len())
                .any(|bytes| bytes == b"client-script-probe")
        );
        Ok(())
    }

    #[test]
    fn file_sets_become_the_same_packages_as_on_stock() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("sets");
        fs::create_dir_all(root.join("b"))?;
        for (name, text) in [
            ("a.txt", "aaa\n"),
            ("b/one.txt", "one\n"),
            ("b/two.txt", "two\n"),
            (
                "fxmanifest.lua",
                "fx_version 'cerulean'\ngame 'gta5'\nfile_set 'extra' { 'a.txt', 'b/*.txt', 'missing.txt' }\n\
                 file_set 'second' { 'a.txt' }\nfile_set 'resource' { 'a.txt' }\n\
                 file_set 'notalist' { one = 'a.txt' }\nfile_set 'empty' {}\n",
            ),
        ] {
            fs::write(root.join(name), text)?;
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut custom = CustomResources::default();
        custom.start("sets", catalog.resource("sets").unwrap())?;
        let package = custom.configuration(&[]).next().unwrap();
        let stock = [
            ("empty.rpf", "958ab6c9583bb67c6e0bbf718f79f83c038d080d"),
            ("extra.rpf", "5f6c7a3ea0edd158d698721fb8a1cfe817721ec6"),
            ("second.rpf", "601e37ef963737c3d4312c14edbf25777b97887f"),
        ];
        for (file, hash) in stock {
            assert_eq!(package.files[file], hash, "{file}");
            assert!(custom.download("sets", file).is_some());
        }
        assert_eq!(package.files.len(), stock.len() + 1);
        assert_ne!(package.files[ARCHIVE_NAME], stock[2].1);
        assert!(custom.download("sets", "notalist.rpf").is_none());

        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nfile_set '../outside' { 'a.txt' }\n",
        )?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let changed = catalog.resource("sets").unwrap();
        assert!(CustomResources::default().start("sets", changed).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn missing_client_files_leave_a_valid_archive_and_can_return_on_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("clothing");
        fs::create_dir(&root)?;
        let manifest = root.join("fxmanifest.lua");
        fs::write(
            &manifest,
            "fx_version 'cerulean'\ngame 'gta5'\nfiles {'valid.meta', 'lost.meta', 'other/missing.meta', 'lost.meta'}\ndata_file 'SHOP_PED_APPAREL_META_FILE' 'lost.meta'",
        )?;
        fs::write(root.join("valid.meta"), "retained-content")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("clothing").unwrap();
        let mut custom = CustomResources::default();
        for restored in [false, true] {
            if restored {
                fs::write(root.join("lost.meta"), "restored-content")?;
            }
            custom.start("clothing", definition)?;
            let bytes = custom
                .download("clothing", ARCHIVE_NAME)
                .unwrap()
                .bytes()
                .await?;
            let contains = |data: &[u8]| bytes.windows(data.len()).any(|part| part == data);
            assert!(contains(b"retained-content"));
            assert_eq!(contains(b"restored-content"), restored);
            custom.stop("clothing");
        }
        fs::create_dir(root.join("other"))?;
        fs::create_dir(root.join("other/missing.meta"))?;
        assert!(custom.start("clothing", definition).is_err());
        fs::remove_dir(root.join("other/missing.meta"))?;
        fs::remove_file(manifest)?;
        assert!(custom.start("clothing", definition).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn packages_vehicle_metadata_and_publishes_stream_hashes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let pack = directory.path().join("vehicles");
        fs::create_dir_all(pack.join("stream"))?;
        fs::create_dir_all(pack.join("data"))?;
        fs::write(
            pack.join("fxmanifest.lua"),
            r#"
fx_version 'cerulean'
game 'gta5'
files { 'data/*.meta' }
data_file 'VEHICLE_METADATA_FILE' 'data/vehicles.meta'
"#,
        )?;
        let metadata = b"<CVehicleModelInfo__InitDataList />";
        fs::write(pack.join("data/vehicles.meta"), metadata)?;
        let mut asset = b"RSC7".to_vec();
        for field in [165_u32, 1, 2] {
            asset.extend_from_slice(&field.to_le_bytes());
        }
        fs::write(pack.join("stream/demo.yft"), &asset)?;

        let catalog = ResourceCatalog::discover(directory.path())?;
        let mut custom = CustomResources::default();
        custom.start("vehicles", catalog.resource("vehicles").unwrap())?;
        let resource = serde_json::to_value(custom.configuration(&["vehicles"]).next().unwrap())?;
        let stream = &resource["streamFiles"]["demo.yft"];
        assert_eq!(stream["hash"], sha1_hex(&asset));
        assert_eq!(stream["size"], 16);
        assert_eq!(stream["rscVersion"], 165);
        assert_eq!(stream["rscFlags"], stream["size"]);
        assert_eq!(stream["e"], false);
        assert_eq!(stream["rscPagesVirtual"], 1);
        assert_eq!(stream["rscPagesPhysical"], 2);
        assert_eq!(
            custom
                .download("vehicles", "demo.yft")
                .unwrap()
                .bytes()
                .await?
                .as_ref(),
            asset.as_slice()
        );
        assert!(custom.download("vehicles", "stream/demo.yft").is_none());
        assert!(custom.configuration(&["other"]).next().is_none());
        let archive = custom
            .download("vehicles", ARCHIVE_NAME)
            .unwrap()
            .bytes()
            .await?;
        let read = |offset| u32::from_le_bytes(archive[offset..offset + 4].try_into().unwrap());
        assert_eq!(read(8), 4);
        assert_eq!(read(2048 + 16 + 8), 0x8000_0003);
        let metadata_offset = read(2048 + 16 * 3 + 8) as usize;
        assert_eq!(
            &archive[metadata_offset..metadata_offset + metadata.len()],
            metadata
        );
        Ok(())
    }
}
