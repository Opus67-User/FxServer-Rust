use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, ensure};
use axum::{
    body::{Body, Bytes},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};

use sha1::{Digest, Sha1};

use super::{MAX_FILE_BYTES, StreamFile, StreamMetadata, checked_open, index};

const PACK_THRESHOLD: u64 = 32 * 1024 * 1024;
const MAX_PACK_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_TABLE_BYTES: u64 = 8 * 1024 * 1024;
const DOWNLOAD_CHUNK_BYTES: usize = 1024 * 1024;

pub(crate) struct PackReader {
    file: File,
    next: Option<u64>,
}

impl PackReader {
    fn shared(file: File) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self { file, next: None }))
    }

    fn read_chunk(&mut self, offset: u64, bytes: &mut [u8]) -> std::io::Result<bool> {
        let next = self.next.take();
        if next != Some(offset) {
            self.file.seek(SeekFrom::Start(offset))?;
        }
        self.file.read_exact(bytes)?;
        self.next = Some(offset + bytes.len() as u64);
        Ok(next.is_none_or(|position| position == offset))
    }
}

#[derive(Clone)]
pub(crate) enum Content {
    Memory(Bytes),
    Packed {
        file: Arc<Mutex<PackReader>>,
        offset: u64,
        size: usize,
    },
}

impl Content {
    pub(super) fn resident_bytes(&self) -> usize {
        match self {
            Self::Memory(bytes) => bytes.len(),
            Self::Packed { .. } => 0,
        }
    }

    pub(crate) fn response(self) -> Response {
        let (body, length) = match self {
            Self::Memory(bytes) => {
                let length = bytes.len();
                (Body::from(bytes), length)
            }
            Self::Packed { file, offset, size } => {
                let chunks = futures_util::stream::try_unfold(
                    (file, offset, size, Bytes::new()),
                    |(file, offset, remaining, previous)| async move {
                        if remaining == 0 {
                            return Ok::<_, std::io::Error>(None);
                        }
                        tokio::task::spawn_blocking(move || {
                            let length = remaining.min(DOWNLOAD_CHUNK_BYTES);
                            let mut bytes = if previous.is_unique() && previous.len() >= length {
                                let mut bytes = Vec::from(previous);
                                bytes.truncate(length);
                                bytes
                            } else {
                                vec![0; length]
                            };
                            let sequential = file
                                .lock()
                                .map_err(|_| std::io::Error::other("stream pack lock poisoned"))?
                                .read_chunk(offset, &mut bytes)?;
                            let bytes = Bytes::from(bytes);
                            let reusable = if sequential && remaining > length {
                                bytes.clone()
                            } else {
                                Bytes::new()
                            };
                            Ok(Some((
                                bytes,
                                (file, offset + length as u64, remaining - length, reusable),
                            )))
                        })
                        .await?
                    },
                );
                (Body::from_stream(chunks), size)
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

pub(super) fn prepare(
    root: &Path,
    candidates: &[PathBuf],
    location: &index::Location,
    snapshot: &index::Snapshot,
    remaining: usize,
) -> Result<Packed> {
    let size = snapshot.stream_size()?;
    if size < PACK_THRESHOLD.min(remaining as u64) || candidates.is_empty() {
        return Ok(Packed::new());
    }
    ensure!(size <= MAX_PACK_BYTES, "stream pack exceeds disk budget");
    let path = location.pack_path()?;
    if size < 256 * 1024 * 1024 || candidates.len() < BUCKETS {
        return prepare_file(root, candidates, snapshot, &path, size);
    }
    if path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() >= size)
    {
        let key = super::sha1_hex(&serde_json::to_vec(snapshot)?);
        if let Ok(legacy) = load(root, candidates, &path, &key, size) {
            return Ok(legacy);
        }
    }
    let mut groups: [Vec<PathBuf>; BUCKETS] = std::array::from_fn(|_| Vec::new());
    for candidate in candidates {
        groups[bucket(candidate)].push(candidate.clone());
    }
    let mut result = Packed::new();
    for (number, (paths, snapshot)) in groups.into_iter().zip(snapshot.buckets()).enumerate() {
        if paths.is_empty() {
            continue;
        }
        let file = if number == 0 {
            path.clone()
        } else {
            path.with_extension(format!("pack-{number}"))
        };
        result.append(&mut prepare_file(
            root,
            &paths,
            &snapshot,
            &file,
            snapshot.stream_size()?,
        )?);
    }
    Ok(result)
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

fn write_asset(
    root: &Path,
    path: &Path,
    size: u64,
    buffer: &mut [u8],
    output: &mut File,
) -> Result<StreamMetadata> {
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
        output.write_all(&buffer[..len])?;
        remaining -= len;
    }
    ensure!(
        input.read(&mut [0])? == 0,
        "stream grew during cache preparation"
    );
    Ok(StreamMetadata {
        hash: super::super::digest_hex(&hash.finalize()),
        size: size as usize,
        header,
    })
}

fn prepare_file(
    root: &Path,
    candidates: &[PathBuf],
    snapshot: &index::Snapshot,
    path: &Path,
    size: u64,
) -> Result<Packed> {
    let key = super::sha1_hex(&serde_json::to_vec(snapshot)?);
    if let Ok(packed) = load(root, candidates, path, &key, size) {
        return Ok(packed);
    }
    let mut temporary =
        tempfile::NamedTempFile::new_in(path.parent().context("missing stream cache directory")?)?;
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    let lengths = snapshot.stream_lengths();
    let mut offsets = Vec::with_capacity(candidates.len() + 1);
    offsets.push(0u64);
    for path in candidates {
        offsets.push(offsets.last().unwrap() + lengths[path.strip_prefix(root)?]);
    }
    ensure!(offsets.last() == Some(&size), "inconsistent stream lengths");
    let table = std::thread::scope(|scope| -> Result<Vec<StreamMetadata>> {
        let mut jobs = Vec::new();
        for range in worker_ranges(&offsets, workers) {
            let spans = &offsets[range.start..=range.end];
            let paths = &candidates[range];
            let mut output = temporary.reopen()?;
            jobs.push(scope.spawn(move || -> Result<Vec<StreamMetadata>> {
                output.seek(SeekFrom::Start(spans[0]))?;
                let mut table = Vec::with_capacity(paths.len());
                let mut buffer = vec![0u8; 512 * 1024];
                for (path, pair) in paths.iter().zip(spans.windows(2)) {
                    table.push(
                        write_asset(root, path, pair[1] - pair[0], &mut buffer, &mut output)
                            .with_context(|| format!("could not pack {}", path.display()))?,
                    );
                }
                Ok(table)
            }));
        }
        let mut table = Vec::with_capacity(candidates.len());
        for job in jobs {
            table.extend(
                job.join()
                    .map_err(|_| anyhow::anyhow!("stream cache worker panicked"))??,
            );
        }
        Ok(table)
    })?;
    temporary.seek(SeekFrom::Start(size))?;
    let encoded = serde_json::to_vec(&table)?;
    ensure!(
        encoded.len() as u64 <= MAX_TABLE_BYTES,
        "stream pack table too large"
    );
    temporary.write_all(&encoded)?;
    temporary.write_all(&(encoded.len() as u64).to_le_bytes())?;
    temporary.write_all(key.as_bytes())?;
    let file = temporary.persist(path)?;
    entries(root, candidates, file, table, size)
}

fn load(root: &Path, candidates: &[PathBuf], path: &Path, key: &str, size: u64) -> Result<Packed> {
    ensure!(fs::symlink_metadata(path)?.is_file(), "invalid stream pack");
    ensure!(path.canonicalize()? == path, "redirected stream pack");
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::End(-48))?;
    let mut tail = [0; 48];
    file.read_exact(&mut tail)?;
    ensure!(&tail[8..] == key.as_bytes(), "stale stream pack");
    let table_size = u64::from_le_bytes(tail[..8].try_into()?);
    ensure!(
        table_size <= MAX_TABLE_BYTES && len == size + table_size + 48,
        "invalid stream pack length"
    );
    file.seek(SeekFrom::Start(size))?;
    let mut encoded = vec![0; table_size as usize];
    file.read_exact(&mut encoded)?;
    let table = serde_json::from_slice(&encoded)?;
    entries(root, candidates, file, table, size)
}

fn entries(
    root: &Path,
    paths: &[PathBuf],
    file: File,
    table: Vec<StreamMetadata>,
    size: u64,
) -> Result<Packed> {
    ensure!(
        paths.len() == table.len(),
        "invalid stream pack entry count"
    );
    let file = PackReader::shared(file);
    let mut offset = 0;
    let mut entries = Packed::new();
    for (path, metadata) in paths.iter().zip(table) {
        ensure!(
            metadata.size <= MAX_FILE_BYTES,
            "invalid stream pack entry size"
        );
        let bytes = Content::Packed {
            file: Arc::clone(&file),
            offset,
            size: metadata.size,
        };
        offset += metadata.size as u64;
        let relative_path = path.strip_prefix(root)?.to_path_buf();
        entries.insert(
            relative_path.clone(),
            StreamFile {
                relative_path,
                metadata,
                bytes,
            },
        );
    }
    ensure!(offset == size, "invalid stream pack extents");
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn pack_streaming_checks_lengths_and_preserves_the_header_and_hash() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("sample.yft");
        let mut bytes = vec![7; 1031];
        bytes[..4].copy_from_slice(b"RSC7");
        fs::write(&path, &bytes)?;
        let root = root.path().canonicalize()?;
        let mut output = tempfile::tempfile()?;
        let mut buffer = [0; 128];
        let meta = write_asset(&root, &path, bytes.len() as u64, &mut buffer, &mut output)?;
        assert_eq!(
            meta.configuration(),
            StreamMetadata::read(&root, &path, &bytes)?.configuration()
        );
        output.rewind()?;
        let mut copied = Vec::new();
        output.read_to_end(&mut copied)?;
        assert_eq!(bytes, copied);
        assert!(write_asset(&root, &path, 1030, &mut buffer, &mut output).is_err());
        Ok(())
    }

    #[test]
    fn pack_cursor_tracks_interleaved_reads_and_recovers_after_short_reads() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"abcdefgh")?;
        let pack = PackReader::shared(file);
        let mut reader = pack.lock().unwrap();
        let mut chunk = [0; 2];
        assert!(reader.read_chunk(2, &mut chunk)?);
        assert_eq!(&chunk, b"cd");
        assert!(reader.read_chunk(4, &mut chunk)?);
        assert_eq!(&chunk, b"ef");
        assert!(!reader.read_chunk(1, &mut chunk)?);
        assert_eq!(&chunk, b"bc");
        assert!(reader.read_chunk(3, &mut [0; 6]).is_err());
        assert!(reader.next.is_none());
        assert!(reader.read_chunk(3, &mut chunk)?);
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
            file: PackReader::shared(pack),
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
        let file = PackReader::shared(pack);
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
        file.lock().unwrap().file.set_len(6)?;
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
        let file = PackReader::shared(pack);
        let download = |offset| Content::Packed {
            file: file.clone(),
            offset,
            size,
        };
        let (first, second) = tokio::try_join!(download(0).bytes(), download(size as u64).bytes())?;
        assert_eq!(first, expected_first);
        assert_eq!(second, expected_second);
        Ok(())
    }
}
