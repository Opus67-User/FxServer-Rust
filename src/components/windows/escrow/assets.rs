use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::super::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ};
use crate::{escrow::MAX_FILE, scripting::manifest};

const MAX_PACKAGE: usize = 512 * 1024 * 1024;

pub(super) struct Package {
    root: tempfile::TempDir,
    pub(super) files: BTreeMap<String, PathBuf>,
    remaining: usize,
}

fn regular(path: &Path) -> Result<fs::Metadata> {
    let attributes = path.symlink_metadata()?;
    ensure!(
        attributes.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "linked asset path"
    );
    Ok(attributes)
}

pub(super) fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    ensure!(regular(path)?.is_file(), "not a regular asset");
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let len = file.metadata()?.len();
    ensure!(len <= limit as u64, "asset exceeds size limit");
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len, "asset changed during read");
    Ok(bytes)
}

impl Package {
    pub(super) fn folder(&self) -> Result<&str> {
        self.root
            .path()
            .file_name()
            .and_then(|v| v.to_str())
            .context("invalid staging name")
    }

    fn copy(&mut self, root: &Path, relative: &Path) -> Result<PathBuf> {
        let mut path = root.to_path_buf();
        for part in relative.components() {
            let Component::Normal(segment) = part else {
                anyhow::bail!("non-local asset path")
            };
            let name = segment.to_str().context("non-Unicode asset name")?;
            ensure!(
                !name.ends_with([' ', '.']) && !name.contains(':'),
                "invalid asset name"
            );
            path.push(segment);
            regular(&path)?;
        }
        ensure!(path.canonicalize()? == path, "asset outside resource");
        let target = self.root.path().join(relative);
        if !target.try_exists()? {
            let bytes = read(&path, self.remaining.min(MAX_FILE))?;
            self.remaining -= bytes.len();
            fs::create_dir_all(target.parent().context("missing asset directory")?)?;
            fs::write(&target, bytes)?;
        }
        Ok(target)
    }

    fn streams(&mut self, root: &Path, dir: &Path, depth: usize) -> Result<()> {
        ensure!(depth <= 32, "stream tree too deep");
        let path = root.join(dir);
        ensure!(
            regular(&path)?.is_dir() && path.canonicalize()? == path,
            "invalid stream path"
        );
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let relative = dir.join(entry.file_name());
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid stream file"))?;
            ensure!(
                !name.eq_ignore_ascii_case(".fxap"),
                "metadata cannot be streamed"
            );
            if regular(&entry.path())?.is_dir() {
                self.streams(root, &relative, depth + 1)?;
            } else {
                ensure!(self.files.len() < 16384, "too many stream files");
                let copy = self.copy(root, &relative)?;
                ensure!(
                    self.files.insert(name, copy).is_none(),
                    "duplicate stream file"
                );
            }
        }
        Ok(())
    }
}

pub(super) fn stage(source: &Path, name: &str, staging: &Path) -> Result<(Package, Value)> {
    ensure!(
        !name.is_empty()
            && name.len() <= 128
            && !name.starts_with(['.', ' '])
            && !name.ends_with(['.', ' '])
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)),
        "invalid protected resource name"
    );
    ensure!(regular(source)?.is_dir(), "invalid resource path");
    let root = source.canonicalize()?;
    let mut package = Package {
        root: tempfile::Builder::new()
            .prefix("package-")
            .tempdir_in(staging)?,
        files: BTreeMap::new(),
        remaining: MAX_PACKAGE,
    };
    let path = package.copy(&root, Path::new("fxmanifest.lua"))?;
    package.copy(&root, Path::new(".fxap"))?;
    let metadata = manifest::read(&path)?;
    let mut serialized = BTreeMap::new();
    for (key, values) in metadata.all_entries() {
        let key = std::str::from_utf8(key)?;
        ensure!(
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "server_script"
                    | "shared_script"
                    | "server_only"
                    | "file_set"
                    | "provide"
                    | "server_export"
                    | "clr_disable_task_scheduler"
            ),
            "unsupported server-side protected resource"
        );
        let strings = values
            .iter()
            .map(|v| std::str::from_utf8(v))
            .collect::<Result<Vec<_>, _>>()?;
        serialized.insert(key, strings);
    }
    let mut count = 0usize;
    for key in ["file", "client_script"] {
        for entry in metadata.entries(key.as_bytes()) {
            let glob = std::str::from_utf8(entry)?;
            ensure!(!glob.starts_with('@'), "cross-resource protected file");
            for file in manifest::file_paths(&root, glob)? {
                count += 1;
                ensure!(count <= 4096, "too many package files");
                ensure!(
                    !file
                        .file_name()
                        .is_some_and(|s| s.eq_ignore_ascii_case(".fxap")),
                    "private metadata in file set"
                );
                package.copy(&root, &file)?;
            }
        }
    }
    if root.join("stream").try_exists()? {
        package.streams(&root, Path::new("stream"), 0)?;
    }
    ensure!(
        package
            .files
            .insert(
                "resource.rpf".into(),
                Path::new("cache/files").join(name).join("resource.rpf")
            )
            .is_none(),
        "stream file conflicts with archive"
    );
    Ok((package, serde_json::to_value(serialized)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(root: &Path, entries: &str) -> Result<()> {
        fs::write(root.join(".fxap"), b"invalid-test")?;
        fs::write(
            root.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\ndependency '/assetpacks'\n{entries}"),
        )?;
        Ok(())
    }

    #[test]
    fn staging_is_a_bounded_private_copy_of_client_files() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let root = source.path();
        fixture(root, "files {'peds.meta'}\nclient_script 'ui/*.lua'")?;
        fs::create_dir_all(root.join("stream/folder"))?;
        fs::create_dir(root.join("ui"))?;
        fs::write(root.join("stream/folder/unit.ymt"), b"stream")?;
        fs::write(root.join("ui/client.lua"), b"client")?;
        fs::write(root.join("peds.meta"), b"metadata")?;
        fs::write(root.join("private.txt"), b"do not stage")?;
        let (package, metadata) = stage(root, "unit", scratch.path())?;
        assert_eq!(metadata["file"][0], "peds.meta");
        assert_eq!(metadata["client_script"][0], "ui/*.lua");
        assert_eq!(package.files.len(), 2);
        assert!(package.files.contains_key("resource.rpf"));
        assert!(!package.files.contains_key(".fxap"));
        let copy = package.root.path();
        assert!(copy.join(".fxap").is_file());
        assert!(copy.join("ui/client.lua").is_file());
        assert!(!copy.join("private.txt").exists());
        fs::write(root.join("stream/folder/unit.ymt"), b"changed")?;
        assert_eq!(read(&package.files["unit.ymt"], 6)?, b"stream");
        assert!(read(&package.files["unit.ymt"], 5).is_err());
        drop(package);
        assert_eq!(fs::read_dir(scratch.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn staging_rejects_private_files_server_code_and_ambiguous_streams() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let root = source.path();
        for entries in [
            "file '.FXAP'",
            "file '../outside.txt'",
            "client_script '@other/client.lua'",
            "server_script 'test.lua'",
            "shared_script 'test.lua'",
            "server_only 'yes'",
            "provide 'another'",
            "file 'missing.meta'",
        ] {
            fixture(root, entries)?;
            assert!(stage(root, "unit", scratch.path()).is_err(), "{entries}");
        }
        fixture(root, "")?;
        for name in ["..", "unsafe/path", "a:b", ".hidden", "name.", "bad;name"] {
            assert!(stage(root, name, scratch.path()).is_err(), "{name}");
        }
        for folder in ["one", "two"] {
            let dir = root.join("stream").join(folder);
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("unit.ymt"), b"stream")?;
        }
        assert!(stage(root, "unit", scratch.path()).is_err());
        assert_eq!(fs::read_dir(scratch.path())?.count(), 0);
        Ok(())
    }
}
