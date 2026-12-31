use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};
use axum::{
    body::{Body, Bytes},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};

use sha1::{Digest, Sha1};

use super::{MAX_FILE_BYTES, StreamFile, StreamHash, StreamMetadata, checked_open, index};

pub(super) const PACK_THRESHOLD: u64 = 32 * 1024 * 1024;
const PACK_FILE_THRESHOLD: usize = 512;
const PACK_BUFFER_BYTES: usize = 512 * 1024;
const MAX_PACK_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_TABLE_BYTES: u64 = 16 * 1024 * 1024;
const DOWNLOAD_CHUNK_BYTES: usize = 1024 * 1024;

type ReadWaiter = tokio::sync::oneshot::Sender<std::io::Result<Bytes>>;
type PendingReads = BTreeMap<(u64, usize), Vec<ReadWaiter>>;

pub(crate) struct PackFile {
    direct: Mutex<BTreeSet<(u64, usize)>>,
    pending: Mutex<PendingReads>,
    file: File,
    #[cfg(not(any(windows, unix)))]
    position: std::sync::Mutex<()>,
}

struct DirectReader {
    file: Arc<PackFile>,
    key: Option<(u64, usize)>,
}

impl Drop for DirectReader {
    fn drop(&mut self) {
        if let Some(key) = self.key {
            self.file
                .direct
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
        }
    }
}

impl DirectReader {
    fn body(self, offset: u64, size: usize) -> Body {
        Body::from_stream(futures_util::stream::try_unfold(
            (self, offset, size, Bytes::new()),
            |(reader, offset, remaining, previous)| async move {
                if remaining == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                tokio::task::spawn_blocking(move || {
                    let length = remaining.min(DOWNLOAD_CHUNK_BYTES);
                    let bytes = reader.file.read_chunk(offset, length, previous)?;
                    let reusable = if remaining > length {
                        bytes.clone()
                    } else {
                        Bytes::new()
                    };
                    Ok(Some((
                        bytes,
                        (reader, offset + length as u64, remaining - length, reusable),
                    )))
                })
                .await?
            },
        ))
    }
}

impl PackFile {
    fn new(file: File) -> Self {
        Self {
            direct: Mutex::default(),
            pending: Mutex::default(),
            file,
            #[cfg(not(any(windows, unix)))]
            position: std::sync::Mutex::new(()),
        }
    }

    fn direct_reader(self: &Arc<Self>, offset: u64, size: usize) -> Option<DirectReader> {
        let key = if size < 64 * 1024 {
            None
        } else {
            let mut active = self.direct.lock().unwrap_or_else(|e| e.into_inner());
            if active.len() >= 128 {
                None
            } else if active.insert((offset, size)) {
                Some((offset, size))
            } else {
                return None;
            }
        };
        Some(DirectReader {
            file: self.clone(),
            key,
        })
    }

    fn read_chunk(&self, offset: u64, length: usize, previous: Bytes) -> std::io::Result<Bytes> {
        let mut bytes = if previous.is_unique() && previous.len() >= length {
            let mut bytes = Vec::from(previous);
            bytes.truncate(length);
            bytes
        } else {
            vec![0; length]
        };
        self.read(&mut bytes, offset)?;
        Ok(Bytes::from(bytes))
    }

    async fn chunk(
        self: &Arc<Self>,
        offset: u64,
        length: usize,
        previous: Bytes,
    ) -> std::io::Result<Bytes> {
        let key = (offset, length);
        let mut leader = false;
        let receiver = if length >= 64 * 1024 {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(waiters) = pending.get_mut(&key) {
                if waiters.len() < 64 {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    waiters.push(tx);
                    Some(rx)
                } else {
                    None
                }
            } else {
                if pending.len() < 128 {
                    pending.insert(key, Vec::new());
                    leader = true;
                }
                None
            }
        } else {
            None
        };
        if let Some(receiver) = receiver {
            drop(previous);
            return receiver.await.map_err(std::io::Error::other)?;
        }
        let file = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let result = file.read_chunk(offset, length, previous);
            if leader {
                let waiters = file
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key)
                    .unwrap_or_default();
                for waiter in waiters {
                    let _ = waiter.send(
                        result
                            .as_ref()
                            .cloned()
                            .map_err(|error| error.kind().into()),
                    );
                }
            }
            result
        })
        .await?
    }

    #[cfg(unix)]
    fn read(&self, bytes: &mut [u8], offset: u64) -> std::io::Result<()> {
        use std::os::unix::fs::FileExt;
        self.file.read_exact_at(bytes, offset)
    }

    #[cfg(windows)]
    fn read(&self, mut bytes: &mut [u8], mut offset: u64) -> std::io::Result<()> {
        use std::io::ErrorKind;
        use std::os::windows::fs::FileExt;
        while !bytes.is_empty() {
            match self.file.seek_read(bytes, offset) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    offset += n as u64;
                    bytes = &mut bytes[n..];
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    fn read(&self, bytes: &mut [u8], offset: u64) -> std::io::Result<()> {
        let _guard = self
            .position
            .lock()
            .map_err(|_| std::io::Error::other("stream pack lock poisoned"))?;
        let mut reader = &self.file;
        reader.seek(SeekFrom::Start(offset))?;
        reader.read_exact(bytes)
    }
}

pub(crate) struct SourceDirectory {
    root: Arc<Path>,
    path: PathBuf,
    links: Arc<Path>,
    open: Mutex<HashMap<Box<str>, Weak<PackFile>>>,
}

#[derive(Clone)]
pub(crate) struct Source {
    directory: Arc<SourceDirectory>,
    size: usize,
    modified: Option<SystemTime>,
    hash: StreamHash,
}

impl Source {
    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.directory.path.join(name)
    }

    pub(super) fn links(&self) -> &Path {
        &self.directory.links
    }

    pub(super) fn hash(&self) -> &str {
        self.hash.as_str()
    }

    pub(super) fn original(&self, name: &str) -> Result<File> {
        self.unchanged(checked_open(&self.directory.root, &self.path(name))?)
    }

    fn linked(&self) -> Result<File> {
        self.unchanged(checked_open(self.links(), &self.links().join(self.hash()))?)
    }

    fn unchanged(&self, mut file: File) -> Result<File> {
        let metadata = file.metadata()?;
        let same_size = metadata.len() == self.size as u64;
        if !same_size || metadata.modified().ok() != self.modified {
            let mut bytes = Vec::new();
            if same_size {
                file.read_to_end(&mut bytes)?;
            }
            ensure!(
                same_size && StreamHash::of(&bytes) == self.hash,
                "the file changed after its resource started"
            );
        }
        Ok(file)
    }

    fn open(&self, name: &str) -> Result<Arc<PackFile>> {
        let directory = &self.directory;
        let reader = |open: &HashMap<_, Weak<PackFile>>| open.get(name).and_then(Weak::upgrade);
        if let Some(file) = reader(&directory.lock()) {
            return Ok(file);
        }
        let file = self
            .original(name)
            .or_else(|error| self.linked().map_err(|_| error))?;
        let mut open = directory.lock();
        if let Some(file) = reader(&open) {
            return Ok(file);
        }
        let file = Arc::new(PackFile::new(file));
        open.retain(|_, file| file.strong_count() > 0);
        open.insert(name.into(), Arc::downgrade(&file));
        Ok(file)
    }
}

impl SourceDirectory {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Box<str>, Weak<PackFile>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Clone)]
pub(crate) enum Asset {
    Memory(Bytes),
    Source(Source),
}

impl Asset {
    pub(crate) async fn open(self, name: &str) -> Result<Content> {
        if let Self::Memory(bytes) = self {
            return Ok(Content::Memory(bytes));
        }
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || self.open_blocking(&name)).await?
    }

    pub(in crate::server::client_resources) fn open_blocking(self, name: &str) -> Result<Content> {
        Ok(match self {
            Self::Memory(bytes) => Content::Memory(bytes),
            Self::Source(source) => Content::Packed {
                file: source.open(name)?,
                offset: 0,
                size: source.size,
            },
        })
    }

    pub(super) fn resident_bytes(&self) -> usize {
        match self {
            Self::Memory(bytes) => bytes.len(),
            Self::Source(_) => 0,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Content {
    Memory(Bytes),
    Packed {
        file: Arc<PackFile>,
        offset: u64,
        size: usize,
    },
}

fn byte_range(left: &str, right: &str, total: usize) -> Option<std::ops::Range<usize>> {
    if !left
        .bytes()
        .chain(right.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if left.is_empty() {
        return Some(total.saturating_sub(right.parse().ok()?)..total);
    }
    let start = left.parse::<usize>().ok()?;
    let end = if right.is_empty() {
        total
    } else {
        let last = right.parse::<usize>().ok()?;
        if last < start {
            return None;
        }
        total.min(last.saturating_add(1))
    };
    Some(start..end)
}

pub(in crate::server::client_resources) fn snapshot_bytes(bytes: Bytes) -> Bytes {
    snapshot_large(bytes, DOWNLOAD_CHUNK_BYTES)
}

#[derive(Clone)]
pub(super) struct Archive(Arc<Mutex<Bytes>>);

impl Archive {
    pub(super) fn new(bytes: Bytes, threshold: usize) -> Self {
        type Pending = std::sync::Weak<Mutex<Bytes>>;
        static WRITER: std::sync::LazyLock<Option<std::sync::mpsc::Sender<Pending>>> =
            std::sync::LazyLock::new(|| {
                let (sender, receiver) = std::sync::mpsc::channel::<Pending>();
                std::thread::Builder::new()
                    .name("archive-snapshots".into())
                    .spawn(move || {
                        for archive in receiver {
                            let Some(archive) = archive.upgrade() else {
                                continue;
                            };
                            let bytes = lock(&archive).clone();
                            let mapped = snapshot_large(bytes, 0);
                            *lock(&archive) = mapped;
                        }
                    })
                    .ok()?;
                Some(sender)
            });
        let large = bytes.len() >= threshold;
        let archive = Self(Arc::new(Mutex::new(bytes)));
        if large && let Some(writer) = WRITER.as_ref() {
            let _ = writer.send(Arc::downgrade(&archive.0));
        }
        archive
    }

    pub(super) fn bytes(&self) -> Bytes {
        lock(&self.0).clone()
    }
}

fn lock(bytes: &Mutex<Bytes>) -> std::sync::MutexGuard<'_, Bytes> {
    bytes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn snapshot_large(bytes: Bytes, threshold: usize) -> Bytes {
    if bytes.len() >= threshold
        && let Ok(mut file) = tempfile::tempfile()
        && file.write_all(&bytes).is_ok()
        && let Ok(view) = unsafe { memmap2::Mmap::map(&file) }
    {
        return Bytes::from_owner(view);
    }
    bytes
}

impl Content {
    pub(crate) fn serve(self, headers: &axum::http::HeaderMap, hash: Option<&str>) -> Response {
        use axum::http::StatusCode;
        let tag = hash.and_then(|v| HeaderValue::from_str(&format!("\"{v}\"")).ok());
        let total = match &self {
            Self::Memory(bytes) => bytes.len(),
            Self::Packed { size, .. } => *size,
        };
        let request = headers
            .get(header::RANGE)
            .filter(|_| headers.get_all(header::RANGE).iter().count() == 1)
            .filter(|_| {
                headers
                    .get(header::IF_RANGE)
                    .is_none_or(|condition| Some(condition) == tag.as_ref())
            })
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("bytes="))
            .and_then(|s| s.split_once('-'));
        let mut response = match request.and_then(|(left, right)| byte_range(left, right, total)) {
            None => self.response(),
            Some(range) if range.is_empty() => (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response(),
            Some(range) => {
                let mut part = match self {
                    Self::Memory(bytes) => Self::Memory(bytes.slice(range.clone())),
                    Self::Packed { file, offset, .. } => Self::Packed {
                        file,
                        offset: offset + range.start as u64,
                        size: range.len(),
                    },
                }
                .response();
                *part.status_mut() = StatusCode::PARTIAL_CONTENT;
                part.headers_mut().insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!(
                        "bytes {}-{}/{total}",
                        range.start,
                        range.end - 1
                    ))
                    .unwrap(),
                );
                part
            }
        };
        response
            .headers_mut()
            .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Some(tag) = tag {
            response.headers_mut().insert(header::ETAG, tag);
        }
        response
    }

    pub(crate) fn response(self) -> Response {
        let (body, length) = match self {
            Self::Memory(bytes) => {
                let length = bytes.len();
                (Body::from(bytes), length)
            }
            Self::Packed { file, offset, size } => {
                if let Some(reader) = file.direct_reader(offset, size) {
                    (reader.body(offset, size), size)
                } else {
                    let chunks = futures_util::stream::try_unfold(
                        (file, offset, size, Bytes::new()),
                        |(reader, offset, remaining, previous)| async move {
                            if remaining == 0 {
                                return Ok::<_, std::io::Error>(None);
                            }
                            let length = remaining.min(DOWNLOAD_CHUNK_BYTES);
                            let bytes = reader.chunk(offset, length, previous).await?;
                            let reusable = if remaining > length {
                                bytes.clone()
                            } else {
                                Bytes::new()
                            };
                            Ok(Some((
                                bytes,
                                (reader, offset + length as u64, remaining - length, reusable),
                            )))
                        },
                    );
                    (Body::from_stream(chunks), size)
                }
            }
        };
        (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/octet-stream"),
                ),
                (header::CONTENT_LENGTH, HeaderValue::from(length)),
            ],
            body,
        )
            .into_response()
    }

    #[cfg(test)]
    pub(crate) async fn bytes(self) -> Result<Bytes> {
        Ok(axum::body::to_bytes(self.response().into_body(), super::MAX_RESOURCE_BYTES).await?)
    }
}

pub(super) type Packed = BTreeMap<PathBuf, StreamFile>;

pub(super) struct Sources<'a> {
    root: Arc<Path>,
    links: Arc<Path>,
    snapshot: &'a index::Snapshot,
    directories: HashMap<PathBuf, Arc<SourceDirectory>>,
}

impl<'a> Sources<'a> {
    pub(super) fn new(
        root: &Path,
        location: &index::Location,
        snapshot: &'a index::Snapshot,
    ) -> Self {
        Self {
            root: root.into(),
            links: location.links().into(),
            snapshot,
            directories: HashMap::new(),
        }
    }

    pub(super) fn lists(&self, path: &Path) -> bool {
        self.snapshot.modified(path).is_some()
    }

    pub(super) fn file(&mut self, path: &Path, metadata: StreamMetadata) -> Result<StreamFile> {
        self.entry(path, metadata, self.snapshot.modified(path))
    }

    fn entry(
        &mut self,
        path: &Path,
        metadata: StreamMetadata,
        modified: Option<SystemTime>,
    ) -> Result<StreamFile> {
        let parent = path.parent().context("invalid stream path")?;
        if !self.directories.contains_key(parent) {
            let directory = SourceDirectory {
                root: Arc::clone(&self.root),
                path: self.root.join(parent),
                links: Arc::clone(&self.links),
                open: Mutex::default(),
            };
            self.directories
                .insert(parent.to_owned(), Arc::new(directory));
        }
        let bytes = Asset::Source(Source {
            directory: Arc::clone(&self.directories[parent]),
            size: metadata.size,
            modified,
            hash: metadata.hash,
        });
        Ok(StreamFile { bytes, metadata })
    }
}

pub(super) fn prepare(
    root: &Path,
    candidates: &[PathBuf],
    location: &index::Location,
    snapshot: &index::Snapshot,
    workers: usize,
) -> Result<Packed> {
    let size = snapshot.stream_size()?;
    if candidates.is_empty() || (size < PACK_THRESHOLD && candidates.len() < PACK_FILE_THRESHOLD) {
        return Ok(Packed::new());
    }
    ensure!(
        size <= MAX_PACK_BYTES,
        "stream pack needs {size} bytes, limit is {MAX_PACK_BYTES} per resource"
    );
    let path = location.pack_path()?;
    if size < 256 * 1024 * 1024 || candidates.len() < BUCKETS {
        return prepare_file(root, candidates, snapshot, location, &path, workers.min(4));
    }
    prepare_buckets(root, candidates, snapshot, location, &path, workers)
}

fn prepare_buckets(
    root: &Path,
    candidates: &[PathBuf],
    snapshot: &index::Snapshot,
    location: &index::Location,
    path: &Path,
    parallelism: usize,
) -> Result<Packed> {
    let mut groups: [Vec<PathBuf>; BUCKETS] = std::array::from_fn(|_| Vec::new());
    for candidate in candidates {
        groups[bucket(candidate)].push(candidate.clone());
    }
    let buckets = groups
        .into_iter()
        .zip(snapshot.buckets())
        .enumerate()
        .filter(|(_, (paths, _))| !paths.is_empty())
        .collect::<Vec<_>>();
    let workers = parallelism.min(buckets.len());
    let packs = run_workers((0..workers).collect(), |start| {
        let mut packed = Packed::new();
        for (number, (paths, snapshot)) in buckets.iter().skip(start).step_by(workers) {
            let file = if *number == 0 {
                path.to_owned()
            } else {
                path.with_extension(format!("pack-{number}"))
            };
            packed.append(&mut prepare_file(
                root, paths, snapshot, location, &file, 1,
            )?);
        }
        Ok(packed)
    })?;
    Ok(packs.into_iter().flatten().collect())
}

fn run_workers<I: Send, T: Send>(
    inputs: Vec<I>,
    work: impl Fn(I) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    if inputs.len() <= 1 {
        return inputs.into_iter().map(work).collect();
    }
    std::thread::scope(|scope| {
        let work = &work;
        let jobs = inputs
            .into_iter()
            .map(|input| {
                let watched = crate::watchdog::current();
                scope.spawn(move || {
                    crate::watchdog::adopt(watched);
                    work(input)
                })
            })
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|job| {
                job.join()
                    .map_err(|_| anyhow::anyhow!("stream cache worker panicked"))?
            })
            .collect()
    })
}

pub(super) const BUCKETS: usize = 16;

pub(super) fn bucket(path: &Path) -> usize {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let asset = name.strip_suffix(".stream_raw").unwrap_or(&name);
    crc32fast::hash(asset.as_bytes()) as usize % BUCKETS
}

fn worker_ranges(offsets: &[u64], workers: usize) -> Vec<std::ops::Range<usize>> {
    let count = offsets.len() - 1;
    let workers = workers.min(count);
    let mut ranges = Vec::with_capacity(workers);
    let mut first = 0;
    for left in (2..=workers).rev() {
        let target = offsets[first] + (offsets[count] - offsets[first]).div_ceil(left as u64);
        let last = count - left + 1;
        let mut end = offsets
            .partition_point(|&offset| offset < target)
            .clamp(first + 1, last);
        if end > first + 1 && offsets[end - 1].abs_diff(target) < offsets[end].abs_diff(target) {
            end -= 1;
        }
        ranges.push(first..end);
        first = end;
    }
    ranges.push(first..count);
    ranges
}

fn hash_asset(root: &Path, path: &Path, size: u64, buffer: &mut [u8]) -> Result<StreamMetadata> {
    crate::watchdog::check_in();
    let mut input = checked_open(root, path)?;
    let metadata = input.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() == size && size <= MAX_FILE_BYTES as u64,
        "invalid stream size during cache preparation"
    );
    let mut hash = Sha1::new();
    let mut remaining = size as usize;
    let first = remaining.min(buffer.len());
    input.read_exact(&mut buffer[..first])?;
    let header = StreamMetadata::header(root, path, &buffer[..first])?;
    while remaining > 0 {
        let len = remaining.min(buffer.len());
        if remaining != size as usize {
            input.read_exact(&mut buffer[..len])?;
        }
        hash.update(&buffer[..len]);
        remaining -= len;
    }
    ensure!(
        input.read(&mut [0])? == 0,
        "stream grew during cache preparation"
    );
    Ok(StreamMetadata {
        hash: super::StreamHash::from_digest(hash.finalize().into()),
        size: size as usize,
        header,
    })
}

fn prepare_file(
    root: &Path,
    candidates: &[PathBuf],
    snapshot: &index::Snapshot,
    location: &index::Location,
    path: &Path,
    workers: usize,
) -> Result<Packed> {
    let size = snapshot.stream_size()?;
    let key = super::sha1_hex(&serde_json::to_vec(snapshot)?);
    let restore = |table| entries(Sources::new(root, location, snapshot), table, size);
    if let Ok(packed) = load(path, &key, size).and_then(restore) {
        return Ok(packed);
    }
    let temporary =
        tempfile::NamedTempFile::new_in(path.parent().context("missing stream cache directory")?)?;
    let lengths = snapshot.stream_lengths();
    let mut offsets = Vec::with_capacity(candidates.len() + 1);
    offsets.push(0u64);
    for path in candidates {
        offsets.push(offsets.last().unwrap() + lengths[path.strip_prefix(root)?]);
    }
    ensure!(offsets.last() == Some(&size), "inconsistent stream lengths");
    let tables = run_workers(worker_ranges(&offsets, workers), |range| {
        let spans = &offsets[range.start..=range.end];
        let paths = &candidates[range];
        let mut table = Vec::with_capacity(paths.len());
        let mut buffer = vec![0u8; PACK_BUFFER_BYTES];
        for (path, pair) in paths.iter().zip(spans.windows(2)) {
            table.push(
                hash_asset(root, path, pair[1] - pair[0], &mut buffer)
                    .with_context(|| format!("could not read {}", path.display()))?,
            );
        }
        Ok(table)
    })?;
    let table = tables.into_iter().flatten().collect::<Vec<_>>();
    let _ = save(temporary, path, &key, &table);
    restore(table)
}

fn save(
    mut temporary: tempfile::NamedTempFile,
    path: &Path,
    key: &str,
    table: &[StreamMetadata],
) -> Result<()> {
    let encoded = serde_json::to_vec(table)?;
    ensure!(
        encoded.len() as u64 <= MAX_TABLE_BYTES,
        "stream pack table too large"
    );
    temporary.write_all(&encoded)?;
    temporary.write_all(&(encoded.len() as u64).to_le_bytes())?;
    temporary.write_all(key.as_bytes())?;
    temporary.persist(path)?;
    Ok(())
}

fn load(path: &Path, key: &str, size: u64) -> Result<Vec<StreamMetadata>> {
    ensure!(fs::symlink_metadata(path)?.is_file(), "invalid stream pack");
    ensure!(path.canonicalize()? == path, "redirected stream pack");
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::End(-48))?;
    let mut tail = [0; 48];
    file.read_exact(&mut tail)?;
    ensure!(&tail[8..] == key.as_bytes(), "stale stream pack");
    let table_size = u64::from_le_bytes(tail[..8].try_into()?);
    let copied = len == size + table_size + 48;
    ensure!(
        table_size <= MAX_TABLE_BYTES && (copied || len == table_size + 48),
        "invalid stream pack length"
    );
    file.seek(SeekFrom::Start(len - table_size - 48))?;
    let mut encoded = vec![0; table_size as usize];
    file.read_exact(&mut encoded)?;
    drop(file);
    let table: Vec<StreamMetadata> = serde_json::from_slice(&encoded)?;
    if copied
        && size > 0
        && let Some(directory) = path.parent()
        && let Ok(temporary) = tempfile::NamedTempFile::new_in(directory)
    {
        let _ = save(temporary, path, key, &table);
    }
    Ok(table)
}

fn entries(mut sources: Sources<'_>, table: Vec<StreamMetadata>, size: u64) -> Result<Packed> {
    let snapshot = sources.snapshot;
    ensure!(
        snapshot.streams().count() == table.len(),
        "invalid stream pack entry count"
    );
    let mut offset = 0;
    let mut entries = Packed::new();
    for ((path, modified), metadata) in snapshot.streams().zip(table) {
        ensure!(
            metadata.size <= MAX_FILE_BYTES && offset + metadata.size as u64 <= size,
            "invalid stream pack entry size"
        );
        offset += metadata.size as u64;
        let file = sources.entry(path, metadata, modified)?;
        entries.insert(path.to_owned(), file);
    }
    ensure!(offset == size, "invalid stream pack extents");
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::super::{CustomResources, build, sha1_hex};
    use super::*;
    use crate::resources::ResourceCatalog;

    #[test]
    fn simultaneous_reads_share_exact_slices_and_outlive_a_canceled_leader() -> Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()?;
        runtime.block_on(async {
            let mut file = tempfile::tempfile()?;
            let length = 128 * 1024;
            file.write_all(&vec![4; length])?;
            file.write_all(&[5])?;
            let file = Arc::new(PackFile::new(file));
            let (release, wait) = std::sync::mpsc::channel();
            let blocker = tokio::task::spawn_blocking(move || wait.recv());
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let response = || {
                Content::Packed {
                    file: file.clone(),
                    offset: 0,
                    size: length,
                }
                .response()
            };
            let one = response();
            assert!(file.direct_reader(0, length).is_none());
            assert!(file.direct_reader(1, length).is_some());
            assert!(file.direct_reader(0, length - 1).is_some());
            let two = response();
            assert_eq!(file.direct.lock().unwrap().len(), 1);
            let mut leader = Box::pin(file.chunk(0, length, Bytes::new()));
            assert!(leader.as_mut().poll(&mut cx).is_pending());
            let mut first = Box::pin(file.chunk(0, length, Bytes::new()));
            let mut second = Box::pin(file.chunk(0, length, Bytes::new()));
            let mut shifted = Box::pin(file.chunk(1, length, Bytes::new()));
            let mut short = Box::pin(file.chunk(0, length - 1, Bytes::new()));
            let mut failed = Box::pin(file.chunk(2, length, Bytes::new()));
            let mut also_failed = Box::pin(file.chunk(2, length, Bytes::new()));
            for read in [
                &mut first,
                &mut second,
                &mut shifted,
                &mut short,
                &mut failed,
                &mut also_failed,
            ] {
                assert!(read.as_mut().poll(&mut cx).is_pending());
            }
            assert_eq!(file.pending.lock().unwrap().len(), 4);
            drop(leader);
            drop((one, two));
            assert!(file.direct.lock().unwrap().is_empty());
            release.send(())?;
            blocker.await??;
            let (a, b) = (first.await?, second.await?);
            assert_eq!(a.as_ptr(), b.as_ptr());
            assert!(a.iter().all(|&b| b == 4));
            assert_eq!(shifted.await?[length - 1], 5);
            assert_eq!(short.await?.len(), length - 1);
            assert_eq!(
                failed.await.unwrap_err().kind(),
                std::io::ErrorKind::UnexpectedEof
            );
            assert_eq!(
                also_failed.await.unwrap_err().kind(),
                std::io::ErrorKind::UnexpectedEof
            );
            assert!(file.pending.lock().unwrap().is_empty());
            Ok(())
        })
    }

    #[tokio::test]
    async fn large_archive_is_file_backed_and_range_outlives_owner() -> Result<()> {
        let mut bytes = vec![0; DOWNLOAD_CHUNK_BYTES + 3];
        bytes[DOWNLOAD_CHUNK_BYTES..].copy_from_slice(b"end");
        let input = Bytes::from(bytes);
        let archive = snapshot_bytes(input.clone());
        assert_ne!(input.as_ptr(), archive.as_ptr());
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=-3"));
        let response = Content::Memory(archive.clone()).serve(&headers, None);
        drop(archive);
        assert_eq!(response.status(), 206);
        assert_eq!(axum::body::to_bytes(response.into_body(), 3).await?, "end");
        Ok(())
    }

    #[tokio::test]
    async fn ranges_stay_inside_each_packed_or_resident_file() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"prefixABCDsuffix")?;
        for content in [
            Content::Memory(Bytes::from_static(b"ABCD")),
            Content::Packed {
                file: Arc::new(PackFile::new(file)),
                offset: 6,
                size: 4,
            },
        ] {
            for (spec, status, expected) in [
                ("1-2", 206, "BC"),
                ("2-", 206, "CD"),
                ("-1", 206, "D"),
                ("0-99", 206, "ABCD"),
                ("4-", 416, ""),
                ("1-2,3-", 200, "ABCD"),
            ] {
                let mut h = axum::http::HeaderMap::new();
                h.insert(header::RANGE, format!("bytes={spec}").parse()?);
                h.insert(header::IF_RANGE, r#""v1""#.parse()?);
                let r = content.clone().serve(&h, Some("v1"));
                assert_eq!(r.status(), status);
                assert_eq!(axum::body::to_bytes(r.into_body(), 10).await?, expected);
                assert_eq!(content.clone().serve(&h, Some("v2")).status(), 200);
            }
        }
        Ok(())
    }

    const MANIFEST: &str = "fx_version 'cerulean'\ngame 'gta5'";

    fn stream_fixture(count: usize) -> Result<(tempfile::TempDir, ResourceCatalog)> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("assets");
        let stream = root.join("stream");
        fs::create_dir_all(&stream)?;
        fs::write(root.join("fxmanifest.lua"), MANIFEST)?;
        for id in 0..count {
            fs::write(stream.join(format!("{id}.ytd")), b"x")?;
        }
        let catalog = ResourceCatalog::discover(directory.path())?;
        Ok((directory, catalog))
    }

    async fn download(resources: &CustomResources, name: &str) -> Result<Bytes> {
        resources.download("assets", name).unwrap().bytes().await
    }

    #[test]
    fn hard_linked_sidecars_match_clean_restarts() -> Result<()> {
        check_linked_sidecars(|target, link| fs::hard_link(target, link), false)
    }

    #[cfg(any(unix, windows))]
    #[test]
    #[cfg_attr(windows, ignore = "requires permission to create symbolic links")]
    fn symbolically_linked_sidecars_match_clean_restarts_and_reject_redirection() -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::symlink;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as symlink;
        check_linked_sidecars(|target, link| symlink(target, link), true)
    }

    fn check_linked_sidecars(
        link: impl Fn(&Path, &Path) -> std::io::Result<()>,
        symbolic: bool,
    ) -> Result<()> {
        for count in [1, PACK_FILE_THRESHOLD] {
            let (directory, catalog) = stream_fixture(count)?;
            let definition = catalog.resource("assets").unwrap();
            let target = definition.root.join("header.bin");
            let raw = definition.root.join("stream/0.ytd.stream_raw");
            let mut header = *b"RSC7\x10\0\0\0\x01\0\0\0\x02\0\0\0";
            fs::write(&target, header)?;
            link(&target, &raw)?;
            assert_eq!(raw.is_symlink(), symbolic);
            let start = |mut resources: CustomResources| -> Result<u32> {
                resources.start("assets", definition)?;
                Ok(resources.streams["assets"].entries["0.ytd"]
                    .metadata
                    .header
                    .unwrap()
                    .version)
            };
            let cached = || start(CustomResources::new(directory.path()));
            assert_eq!(cached()?, 16);
            let modified = target.metadata()?.modified()?;
            header[4] = 18;
            fs::write(&target, header)?;
            File::options()
                .write(true)
                .open(&target)?
                .set_modified(modified)?;
            let clean = start(CustomResources::default())?;
            assert_eq!(clean, 18);
            assert_eq!(cached()?, clean);
            if symbolic {
                fs::remove_file(&target)?;
                let outside = directory.path().join("outside.bin");
                fs::write(&outside, header)?;
                link(&outside, &target)?;
                for restart in [cached(), start(CustomResources::default())] {
                    assert!(format!("{:#}", restart.unwrap_err()).contains("inside its resource"));
                }
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn bucket_packs_reuse_the_same_layout_across_worker_counts() -> Result<()> {
        let (directory, catalog) = stream_fixture(64)?;
        let root = &catalog.resource("assets").unwrap().root;
        let location = index::Location::new(directory.path(), root).unwrap();
        let path = location.pack_path()?;
        let mut candidates = Vec::new();
        let mut snapshot = Vec::new();
        for id in 0..64 {
            let relative = PathBuf::from(format!("stream/{id}.ytd"));
            let file = root.join(&relative);
            fs::write(&file, [id; 32])?;
            snapshot.push((
                relative,
                32,
                index::Stamp::Modified(file.metadata()?.modified()?),
            ));
            candidates.push(file);
        }
        let snapshot = index::Snapshot::from_entries(snapshot);
        let prepare =
            |workers| prepare_buckets(root, &candidates, &snapshot, &location, &path, workers);
        let first = prepare(3)?;
        fs::rename(root.join("stream"), root.join("offline"))?;
        let warm = prepare(32)?;
        fs::rename(root.join("offline"), root.join("stream"))?;
        for files in [first, warm] {
            assert_eq!(files.len(), candidates.len());
            for id in 0..64 {
                let name = format!("{id}.ytd");
                let file = &files[&Path::new("stream").join(&name)];
                assert_eq!(file.metadata.hash.as_str(), sha1_hex(&[id; 32]));
                assert_eq!(file.bytes.resident_bytes(), 0);
                let content = file.bytes.clone().open(&name).await?;
                assert_eq!(content.bytes().await?.as_ref(), &[id; 32]);
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn large_streams_are_served_from_their_source_without_a_copy() -> Result<()> {
        let (directory, catalog) = stream_fixture(3)?;
        let definition = catalog.resource("assets").unwrap();
        let bulk = definition.root.join("stream/bulk.ytd");
        File::create(&bulk)?.set_len(PACK_THRESHOLD)?;
        let location = index::Location::new(directory.path(), &definition.root).unwrap();
        let pack = location.pack_path()?;
        let start = || -> Result<CustomResources> {
            let mut custom = CustomResources::new(directory.path());
            custom.start("assets", definition)?;
            Ok(custom)
        };
        let cold = start()?;
        let table = fs::read(&pack)?;
        assert!(table.len() < 4096);

        let mut copied = vec![0; PACK_THRESHOLD as usize + 3];
        copied.extend(&table);
        fs::write(&pack, copied)?;
        let upgraded = start()?;
        assert_eq!(fs::read(&pack)?, table);
        for resources in [&cold, &upgraded] {
            assert_eq!(resources.streams["assets"].file_bytes, 0);
            assert_eq!(download(resources, "1.ytd").await?.as_ref(), b"x");
        }

        let asset = |name| cold.download_with_hash("assets", name).unwrap().0;
        let readers = [
            asset("2.ytd").open("2.ytd").await?,
            asset("2.ytd").open("2.ytd").await?,
        ];
        let [
            Content::Packed { file: a, .. },
            Content::Packed { file: b, .. },
        ] = &readers
        else {
            panic!("a large resource stayed in memory");
        };
        assert!(Arc::ptr_eq(a, b));
        drop(readers);
        fs::write(definition.root.join("stream/2.ytd"), b"longer")?;
        let error = asset("2.ytd").open("2.ytd").await.err().unwrap();
        assert!(format!("{error:#}").contains("changed after its resource started"));
        Ok(())
    }

    #[tokio::test]
    async fn small_packs_handle_duplicates_corruption_and_same_size_edits() -> Result<()> {
        let (directory, catalog) = stream_fixture(PACK_FILE_THRESHOLD - 2)?;
        let definition = catalog.resource("assets").unwrap();
        let stream = definition.root.join("stream");
        fs::create_dir(stream.join("a"))?;
        fs::create_dir(stream.join("b"))?;
        let selected = stream.join("a/model.ytd");
        let raw = stream.join("a/model.ytd.stream_raw");
        fs::write(&selected, b"first")?;
        fs::write(&raw, b"RSC7\x10\0\0\0\x01\0\0\0\x02\0\0\0")?;
        let pack = index::Location::new(directory.path(), &definition.root)
            .unwrap()
            .pack_path()?;
        let start = || -> Result<CustomResources> {
            let mut custom = CustomResources::new(directory.path());
            custom.start("assets", definition)?;
            Ok(custom)
        };
        let before = start()?;
        assert!(!pack.exists());
        fs::write(stream.join("b/model.ytd"), b"ignored")?;
        let cold = start()?;
        assert!(pack.is_file());
        let warm = start()?;
        for resources in [&before, &cold, &warm] {
            let streams = &resources.streams["assets"];
            assert_eq!(streams.file_bytes, 0);
            let model = &streams.entries["model.ytd"];
            assert_eq!(model.metadata.header.unwrap().version, 16);
            assert_eq!(model.metadata.hash.as_str(), sha1_hex(b"first"));
            assert_eq!(download(resources, "model.ytd").await?.as_ref(), b"first");
        }
        let table = fs::read(&pack)?;
        let mut damaged = table.clone();
        damaged[0] ^= 1;
        fs::write(&pack, damaged)?;
        let repaired = start()?;
        assert_eq!(fs::read(&pack)?, table);
        assert_eq!(download(&repaired, "0.ytd").await?.as_ref(), b"x");
        let edit = |path: &Path, data: &[u8]| -> Result<()> {
            fs::write(path, data)?;
            File::options()
                .write(true)
                .open(path)?
                .set_modified(std::time::SystemTime::UNIX_EPOCH)?;
            Ok(())
        };
        edit(&selected, b"other")?;
        let edited = start()?;
        let model = &edited.streams["assets"].entries["model.ytd"];
        assert_eq!(model.metadata.hash.as_str(), sha1_hex(b"other"));
        assert_eq!(download(&edited, "model.ytd").await?.as_ref(), b"other");
        edit(&raw, b"RSC7\x12\0\0\0\x01\0\0\0\x02\0\0\0")?;
        let changed = start()?;
        let model = &changed.streams["assets"].entries["model.ytd"];
        assert_eq!(model.metadata.header.unwrap().version, 18);
        fs::remove_file(&pack)?;
        fs::create_dir(&pack)?;
        let fallback = start()?;
        assert_eq!(download(&fallback, "model.ytd").await?.as_ref(), b"other");
        Ok(())
    }

    #[test]
    fn files_in_the_stream_folder_need_no_memory_and_registered_ones_win() -> Result<()> {
        let (directory, catalog) = stream_fixture(PACK_FILE_THRESHOLD)?;
        let definition = catalog.resource("assets").unwrap();
        let registered = definition.root.join("0.ytd");
        fs::write(&registered, b"startup")?;
        let mut custom = CustomResources::new(directory.path());
        custom.register_asset("assets", &definition.root, &registered)?;
        let startup = &custom.streams["assets"];
        let build = |budget| {
            build(
                "assets",
                definition,
                startup.as_ref().clone(),
                budget,
                Some(directory.path()),
                None,
            )
        };
        for _ in 0..2 {
            assert!(build(MANIFEST.len() - 1).is_err());
            let (archive, streams, _) = build(MANIFEST.len())?;
            assert_eq!(archive.file_bytes, MANIFEST.len());
            assert_eq!(streams.entries.len(), PACK_FILE_THRESHOLD);
            assert_eq!(streams.file_bytes, b"startup".len());
            assert_eq!(
                streams.entries["0.ytd"].metadata.hash.as_str(),
                sha1_hex(b"startup")
            );
        }
        Ok(())
    }

    #[test]
    fn splits_skewed_packs_by_bytes_and_preserves_every_entry() {
        let offsets = [0, 100, 200, 300, 400, 401, 402, 403, 404];
        assert_eq!(worker_ranges(&offsets, 4), [0..1, 1..2, 2..3, 3..8]);
        for offsets in [&[0, 0, 0, 0, 0, 1][..], &[0, 2, 2], &[0, 1]] {
            let ranges = worker_ranges(offsets, 4);
            assert!(ranges.iter().all(|range| !range.is_empty()));
            assert!(ranges.into_iter().flatten().eq(0..offsets.len() - 1));
        }
    }

    #[test]
    fn hashing_checks_the_length_and_keeps_the_header() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("sample.yft");
        let mut bytes = vec![7; 1031];
        bytes[..4].copy_from_slice(b"RSC7");
        fs::write(&path, &bytes)?;
        let root = root.path().canonicalize()?;
        let mut buffer = [0; 128];
        let meta = hash_asset(&root, &path, bytes.len() as u64, &mut buffer)?;
        assert_eq!(
            serde_json::to_vec(&super::super::StreamDescription(&meta))?,
            serde_json::to_vec(&super::super::StreamDescription(&StreamMetadata::read(
                &root, &path, &bytes
            )?))?
        );
        assert!(hash_asset(&root, &path, 1030, &mut buffer).is_err());
        Ok(())
    }

    #[test]
    fn pack_handles_interleaved_reads_and_recovers_after_short_reads() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"abcdefgh")?;
        let reader = PackFile::new(file);
        let mut chunk = [0; 2];
        reader.read(&mut chunk, 2)?;
        assert_eq!(&chunk, b"cd");
        reader.read(&mut chunk, 4)?;
        assert_eq!(&chunk, b"ef");
        reader.read(&mut chunk, 1)?;
        assert_eq!(&chunk, b"bc");
        assert!(reader.read(&mut [0; 6], 3).is_err());
        reader.read(&mut chunk, 3)?;
        assert_eq!(&chunk, b"de");
        Ok(())
    }

    #[tokio::test]
    async fn reuses_only_released_download_buffers() -> Result<()> {
        use futures_util::TryStreamExt;

        let mut pack = tempfile::tempfile()?;
        for value in 1..=3 {
            pack.write_all(&vec![value; DOWNLOAD_CHUNK_BYTES])?;
        }
        let response = Content::Packed {
            file: Arc::new(PackFile::new(pack)),
            offset: 0,
            size: DOWNLOAD_CHUNK_BYTES * 3,
        }
        .response();
        let mut stream = response.into_body().into_data_stream();
        let first = stream.try_next().await?.context("missing first chunk")?;
        assert!(first.iter().all(|&byte| byte == 1));
        let allocation = first.as_ptr() as usize;
        drop(first);
        let second = stream.try_next().await?.context("missing second chunk")?;
        assert_eq!(second.as_ptr() as usize, allocation);
        let third = stream.try_next().await?.context("missing third chunk")?;
        assert_ne!(second.as_ptr(), third.as_ptr());
        assert!(second.iter().all(|&byte| byte == 2));
        assert!(third.iter().all(|&byte| byte == 3));
        assert!(stream.try_next().await?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn packed_responses_keep_lengths_and_reject_truncated_reads() -> Result<()> {
        let mut pack = tempfile::tempfile()?;
        pack.write_all(b"prefix")?;
        pack.write_all(&vec![9; DOWNLOAD_CHUNK_BYTES])?;
        let file = Arc::new(PackFile::new(pack));
        let content = |size| Content::Packed {
            file: Arc::clone(&file),
            offset: 6,
            size,
        };
        for size in [0, 1, DOWNLOAD_CHUNK_BYTES] {
            let response = content(size).response();
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                "application/octet-stream"
            );
            assert_eq!(response.headers()[header::CONTENT_LENGTH], size.to_string());
            let bytes = axum::body::to_bytes(response.into_body(), DOWNLOAD_CHUNK_BYTES).await?;
            assert_eq!(bytes, vec![9; size]);
        }
        assert!(content(DOWNLOAD_CHUNK_BYTES + 1).bytes().await.is_err());
        file.file.set_len(6)?;
        assert!(content(1).bytes().await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_downloads_stop_at_their_own_partial_chunk() -> Result<()> {
        let mut pack = tempfile::tempfile()?;
        let size = DOWNLOAD_CHUNK_BYTES * 2 + 17;
        let pattern = |seed: u8| {
            (0..size)
                .map(|i| seed.wrapping_add((i / 317) as u8))
                .collect::<Vec<_>>()
        };
        let expected_first = pattern(1);
        let expected_second = pattern(2);
        pack.write_all(&expected_first)?;
        pack.write_all(&expected_second)?;
        pack.write_all(b"table")?;
        let file = Arc::new(PackFile::new(pack));
        let download = |offset| Content::Packed {
            file: file.clone(),
            offset,
            size,
        };
        let (first, second) = tokio::try_join!(download(0).bytes(), download(size as u64).bytes())?;
        assert_eq!(first, expected_first);
        assert_eq!(second, expected_second);
        let mut cancelled = download(0).response().into_body().into_data_stream();
        use futures_util::StreamExt;
        assert_eq!(cancelled.next().await.unwrap()?.len(), DOWNLOAD_CHUNK_BYTES);
        drop(cancelled);
        assert_eq!(download(size as u64).bytes().await?, expected_second);
        assert!(download((size * 2) as u64).bytes().await.is_err());
        Ok(())
    }
}
