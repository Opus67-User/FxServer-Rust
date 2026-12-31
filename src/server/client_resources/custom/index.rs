use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{MAX_STREAM_FILES, StreamMetadata, sha1_hex};

pub(super) const DIRECTORY: &str = ".fxserver-stream-index-v1";
pub(super) const LINKS: &str = "links";
const ABANDONED_AFTER: Duration = Duration::from_secs(60 * 60);
const MAX_INDEX_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const MAX_SNAPSHOT_FILES: usize = 2 * MAX_STREAM_FILES;

pub(super) struct Location {
    directory: PathBuf,
    file: PathBuf,
}

#[derive(Deserialize, PartialEq, Serialize)]
pub(super) struct Snapshot(Vec<Entry>);

pub(super) type Entry = (PathBuf, u64, Stamp);

#[derive(Clone, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(untagged)]
pub(super) enum Stamp {
    Modified(SystemTime),
    Header(Vec<u8>),
}

impl Stamp {
    fn modified(&self) -> Option<SystemTime> {
        match self {
            Self::Modified(time) => Some(*time),
            Self::Header(_) => None,
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Index<T> {
    snapshot: Snapshot,
    paths: T,
}

pub(super) type SavedAsset = (PathBuf, StreamMetadata);

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum CachedAsset {
    Saved(SavedAsset),
    Path(PathBuf),
}

pub(super) fn remove_abandoned(server_root: &Path) {
    let directory = server_root.join(DIRECTORY);
    if !fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir()) {
        return;
    }
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let old = |metadata: fs::Metadata| {
            metadata.is_file()
                && metadata
                    .modified()
                    .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > ABANDONED_AFTER))
        };
        if entry.file_name().as_encoded_bytes().starts_with(b".tmp")
            && entry.metadata().is_ok_and(old)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl Location {
    pub(super) fn new(server_root: &Path, resource_root: &Path) -> Option<Self> {
        let directory = server_root.canonicalize().ok()?.join(DIRECTORY);
        let key = sha1_hex(resource_root.as_os_str().as_encoded_bytes());
        let file = directory.join(key);
        Some(Self { directory, file })
    }

    fn check_directory(&self) -> Result<()> {
        ensure!(
            fs::symlink_metadata(&self.directory)?.is_dir(),
            "invalid stream index directory"
        );
        ensure!(
            self.directory.canonicalize()? == self.directory,
            "redirected stream index directory"
        );
        Ok(())
    }

    pub(super) fn pack_path(&self) -> Result<PathBuf> {
        self.ensure_directory()?;
        Ok(self.file.with_extension("pack"))
    }

    pub(super) fn links(&self) -> PathBuf {
        self.file.with_extension(LINKS)
    }

    pub(super) fn exists(&self) -> bool {
        self.file.is_file()
    }

    pub(super) fn load(&self, snapshot: &Snapshot) -> Result<Vec<CachedAsset>> {
        self.check_directory()?;
        let metadata = fs::symlink_metadata(&self.file)?;
        ensure!(
            metadata.is_file() && metadata.len() <= MAX_INDEX_BYTES,
            "invalid stream index file"
        );
        let mut bytes = Vec::new();
        fs::File::open(&self.file)?
            .take(MAX_INDEX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_INDEX_BYTES,
            "stream index is too large"
        );
        let index: Index<Vec<CachedAsset>> = serde_json::from_slice(&bytes)?;
        ensure!(
            index.paths.len() <= MAX_STREAM_FILES && index.snapshot == *snapshot,
            "stale stream index"
        );
        Ok(index.paths)
    }

    fn ensure_directory(&self) -> Result<()> {
        match fs::create_dir(&self.directory) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        self.check_directory()
    }

    pub(super) fn save(&self, snapshot: Snapshot, paths: Vec<SavedAsset>) -> Result<()> {
        if paths.is_empty() && !self.file.is_file() {
            return Ok(());
        }
        self.ensure_directory()?;
        let bytes = serde_json::to_vec(&Index { snapshot, paths })?;
        ensure!(
            bytes.len() as u64 <= MAX_INDEX_BYTES,
            "stream index is too large"
        );
        let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)?;
        temporary.write_all(&bytes)?;
        temporary.persist(&self.file)?;
        Ok(())
    }
}

impl Snapshot {
    pub(super) fn buckets(&self) -> [Self; super::packed::BUCKETS] {
        let mut groups = std::array::from_fn(|_| Self(Vec::new()));
        for entry in &self.0 {
            let path = &entry.0;
            if super::stream_extension(path) || super::is_sidecar(path) {
                groups[super::packed::bucket(path)].0.push(entry.clone());
            }
        }
        groups
    }

    pub(super) fn stream_lengths(&self) -> std::collections::BTreeMap<&Path, u64> {
        self.0
            .iter()
            .map(|(path, len, _)| (path.as_path(), *len))
            .collect()
    }

    pub(super) fn streams(&self) -> impl Iterator<Item = (&Path, Option<SystemTime>)> {
        self.0
            .iter()
            .filter(|(path, ..)| super::stream_extension(path))
            .map(|(path, _, stamp)| (path.as_path(), stamp.modified()))
    }

    pub(super) fn modified(&self, path: &Path) -> Option<SystemTime> {
        let found = self
            .0
            .binary_search_by(|(listed, ..)| listed.as_path().cmp(path));
        self.0[found.ok()?].2.modified()
    }

    pub(super) fn stream_size(&self) -> Result<u64> {
        self.0
            .iter()
            .filter(|(path, _, _)| super::stream_extension(path))
            .try_fold(0u64, |sum, (_, len, _)| {
                sum.checked_add(*len).context("stream size overflow")
            })
    }

    pub(super) fn from_entries(entries: Vec<Entry>) -> Self {
        Self(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_old_temporary_files_are_removed() -> Result<()> {
        let root = tempfile::tempdir()?;
        remove_abandoned(root.path());
        let directory = root.path().join(DIRECTORY);
        fs::create_dir(&directory)?;
        let old = SystemTime::now() - 2 * ABANDONED_AFTER;
        for (name, modified) in [
            (".tmpOld", old),
            (".tmpNew", SystemTime::now()),
            ("abc.pack", old),
        ] {
            fs::File::create(directory.join(name))?.set_modified(modified)?;
        }
        remove_abandoned(root.path());
        let kept = |name| directory.join(name).exists();
        assert_eq!(
            [".tmpOld", ".tmpNew", "abc.pack"].map(kept),
            [false, true, true]
        );
        Ok(())
    }

    #[test]
    fn sidecar_edits_only_invalidate_the_owning_pack_bucket() {
        let asset = PathBuf::from("stream/a/clothes.v1.ytd");
        let sidecar = PathBuf::from("stream/a/clothes.v1.ytd.stream_raw");
        let other = PathBuf::from("stream/b/boots.ydd");
        let make = |version, preview_secs| {
            Snapshot::from_entries(vec![
                (asset.clone(), 32, Stamp::Modified(SystemTime::UNIX_EPOCH)),
                (sidecar.clone(), 16, Stamp::Header(vec![version; 16])),
                (other.clone(), 32, Stamp::Modified(SystemTime::UNIX_EPOCH)),
                (
                    "stream/preview.png".into(),
                    64,
                    Stamp::Modified(SystemTime::UNIX_EPOCH + Duration::from_secs(preview_secs)),
                ),
            ])
            .buckets()
        };
        let initial = make(0, 0);
        assert!(initial == make(0, 1));
        let changed = make(1, 0);
        let owner = super::super::packed::bucket(&asset);
        assert_eq!(owner, super::super::packed::bucket(&sidecar));
        assert_ne!(owner, super::super::packed::bucket(&other));
        for (index, (before, after)) in initial.iter().zip(&changed).enumerate() {
            assert_eq!(before != after, index == owner);
        }
    }
}
