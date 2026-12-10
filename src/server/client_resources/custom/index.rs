use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{MAX_FILES, StreamMetadata, sha1_hex};

const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const MAX_SNAPSHOT_FILES: usize = 2 * MAX_FILES;

pub(super) struct Location {
    directory: PathBuf,
    file: PathBuf,
}

#[derive(Deserialize, PartialEq, Serialize)]
pub(super) struct Snapshot(Vec<(PathBuf, u64, SystemTime)>);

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

impl Location {
    pub(super) fn new(server_root: &Path, resource_root: &Path) -> Option<Self> {
        let directory = server_root
            .canonicalize()
            .ok()?
            .join(".fxserver-stream-index-v1");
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
            index.paths.len() <= MAX_FILES && index.snapshot == *snapshot,
            "stale stream index"
        );
        Ok(index.paths)
    }

    pub(super) fn save(&self, snapshot: Snapshot, paths: Vec<SavedAsset>) -> Result<()> {
        if paths.is_empty() && !self.file.is_file() {
            return Ok(());
        }
        match fs::create_dir(&self.directory) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        self.check_directory()?;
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
    pub(super) fn read(root: &Path, paths: &[PathBuf]) -> Result<Self> {
        ensure!(paths.len() <= MAX_SNAPSHOT_FILES, "too many files to index");
        paths
            .iter()
            .map(|path| {
                let relative = path.strip_prefix(root)?.to_path_buf();
                let metadata = fs::symlink_metadata(path)?;
                Ok((relative, metadata.len(), metadata.modified()?))
            })
            .collect::<Result<Vec<_>>>()
            .map(Self)
    }
}
