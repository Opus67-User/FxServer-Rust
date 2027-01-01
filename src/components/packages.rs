use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    escrow::{Imports, MAX_FILE},
    scripting::manifest,
};

const MAX_PACKAGE: usize = 512 * 1024 * 1024;

pub(super) struct Package {
    root: tempfile::TempDir,
    provides: Vec<String>,
    pub(super) files: BTreeMap<String, PathBuf>,
    remaining: usize,
}

#[cfg(windows)]
fn linked(attributes: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    attributes.file_attributes() & super::windows::FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn linked(attributes: &fs::Metadata) -> bool {
    attributes.is_symlink()
}

fn open(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(super::windows::FILE_SHARE_READ);
    }
    options.open(path)
}

fn regular(path: &Path) -> Result<fs::Metadata> {
    let attributes = path.symlink_metadata()?;
    ensure!(!linked(&attributes), "linked asset path");
    Ok(attributes)
}

pub(super) fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    ensure!(regular(path)?.is_file(), "not a regular asset");
    let file = open(path)?;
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

fn javascript(script: &str) -> bool {
    [".js", ".cjs", ".mjs"]
        .iter()
        .any(|extension| script.ends_with(extension))
}

fn provider<'a>(active: &'a BTreeMap<String, Package>, name: &str) -> Result<Option<&'a str>> {
    if let Some((exact, _)) = active.get_key_value(name) {
        return Ok(Some(exact));
    }
    let mut providers = active
        .iter()
        .filter(|(_, package)| package.provides.iter().any(|alias| alias == name));
    let resolved = providers.next().map(|(name, _)| name.as_str());
    ensure!(providers.next().is_none(), "ambiguous Cfx dependency");
    Ok(resolved)
}

pub(super) fn stage(
    source: &Path,
    name: &str,
    staging: &Path,
    marked: bool,
    lua: bool,
    active: &BTreeMap<String, Package>,
    imports: &Imports,
) -> Result<(Package, Value)> {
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
        provides: Vec::new(),
        remaining: MAX_PACKAGE,
    };
    let path = package.copy(&root, Path::new("fxmanifest.lua"))?;
    if marked {
        package.copy(&root, Path::new(".fxap"))?;
    } else {
        ensure!(
            lua && matches!(root.join(".fxap").symlink_metadata(), Err(err) if err.kind() == std::io::ErrorKind::NotFound),
            "unexpected protected marker"
        );
    }
    let metadata = manifest::read(&path)?;
    let mut serialized = BTreeMap::new();
    for (key, values) in metadata.all_entries() {
        let key = std::str::from_utf8(key)?;
        ensure!(
            !key.eq_ignore_ascii_case("clr_disable_task_scheduler")
                && (lua
                    || !matches!(
                        key,
                        "server_script" | "shared_script" | "server_only" | "server_export"
                    )),
            "unsupported server-side protected resource"
        );
        let mut strings = values
            .iter()
            .map(|v| std::str::from_utf8(v).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        if matches!(key, "server_script" | "shared_script") {
            strings.retain(|entry| !javascript(entry));
        }
        if key == "provide" {
            package.provides.clone_from(&strings);
        }
        if matches!(key, "dependency" | "dependencie") {
            let mut kept = Vec::new();
            for entry in strings {
                if entry.starts_with('/') {
                    kept.push(entry);
                } else if let Some(name) = provider(active, &entry)? {
                    kept.push(name.to_owned());
                }
            }
            strings = kept;
        }
        if !strings.is_empty() {
            serialized.insert(key, strings);
        }
    }
    let mut count = 0usize;
    let mut scripts = 0usize;
    let mut public_files = BTreeSet::new();
    let sets = manifest::file_sets(name, &root, &metadata)?;
    for file in sets.values().flatten().collect::<BTreeSet<_>>() {
        if !root.join(file).try_exists()? {
            continue;
        }
        count += 1;
        ensure!(count <= 4096, "too many package files");
        ensure!(
            !file
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(".fxap")),
            "private metadata in file set"
        );
        public_files.insert(
            file.to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase(),
        );
        package.copy(&root, file)?;
    }
    for key in ["file", "client_script", "shared_script", "server_script"] {
        let server = matches!(key, "shared_script" | "server_script");
        for glob in serialized.get_mut(key).into_iter().flatten() {
            if let Some(import) = glob.strip_prefix('@') {
                ensure!(
                    server && lua && import.ends_with(".lua") && !import.contains(['*', '?', '\\']),
                    "unsupported import"
                );
                let (dependency, path) = import.split_once('/').context("missing import path")?;
                let (resolved, library) = match provider(active, dependency)? {
                    Some(name) => (name, active[name].root.path()),
                    None => imports
                        .get(dependency)
                        .map(|(name, root)| (name.as_str(), root.as_path()))
                        .with_context(|| format!("resource {dependency:?} is not available"))?,
                };
                let file = manifest::file_paths(library, path)?
                    .pop()
                    .with_context(|| format!("missing import {import:?}"))?;
                let source = regular(&library.join(file))?;
                ensure!(source.is_file(), "missing import");
                ensure!(
                    source.len() <= crate::scripting::MAX_SOURCE_BYTES,
                    "oversized Lua import"
                );
                if dependency != resolved {
                    *glob = format!("@{resolved}/{path}");
                }
                scripts += 1;
                continue;
            }
            let files = manifest::file_paths(&root, glob)?;
            for file in files {
                let normalized = file
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                if key == "server_script" {
                    ensure!(
                        (!marked || !public_files.contains(&normalized))
                            && !normalized.starts_with("stream/"),
                        "server script in client package"
                    );
                } else {
                    public_files.insert(normalized);
                }
                if server {
                    ensure!(file.extension().is_some_and(|v| v == "lua"), "expected Lua");
                    scripts += 1;
                }
                count += 1;
                ensure!(count <= 4096, "too many package files");
                ensure!(
                    !file
                        .file_name()
                        .is_some_and(|s| s.eq_ignore_ascii_case(".fxap")),
                    "private metadata in file set"
                );
                let target = package.copy(&root, &file)?;
                if server {
                    ensure!(
                        regular(&target)?.len() <= crate::scripting::MAX_SOURCE_BYTES,
                        "oversized Lua source"
                    );
                }
            }
        }
    }
    ensure!(
        !lua || (1..=128).contains(&scripts)
            || (!marked
                && scripts == 0
                && !package.provides.is_empty()
                && !serialized.contains_key("server_script")
                && !serialized.contains_key("shared_script")),
        "invalid Lua script count"
    );
    if root.join("stream").try_exists()? {
        package.streams(&root, Path::new("stream"), 0)?;
    }
    for set in sets.into_keys().chain(["resource.rpf".into()]) {
        let archive = Path::new("cache/files").join(name).join(&set);
        ensure!(
            package.files.insert(set, archive).is_none(),
            "stream file conflicts with archive"
        );
    }
    Ok((package, serde_json::to_value(serialized)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(source: &Path, name: &str, staging: &Path) -> Result<(Package, Value)> {
        stage_as(source, name, staging, [true, false], &BTreeMap::new())
    }

    fn stage_as(
        source: &Path,
        name: &str,
        staging: &Path,
        [marked, lua]: [bool; 2],
        active: &BTreeMap<String, Package>,
    ) -> Result<(Package, Value)> {
        super::stage(source, name, staging, marked, lua, active, &Imports::new())
    }

    fn fixture(root: &Path, entries: &str) -> Result<()> {
        fs::write(root.join(".fxap"), b"invalid-test")?;
        fs::write(
            root.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\ndependency '/assetpacks'\n{entries}"),
        )?;
        Ok(())
    }

    #[test]
    fn licensed_lua_stages_shared_and_private_files_without_direct_downloads() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let root = source.path();
        fixture(
            root,
            "shared_script 'shared.lua'\nserver_script 'server/*.lua'\nserver_export 'Check'",
        )?;
        fs::create_dir(root.join("server"))?;
        fs::write(root.join("shared.lua"), b"\0private fixture")?;
        fs::write(root.join("server/main.lua"), b"\xffbinary fixture")?;
        assert!(stage(root, "unit", scratch.path()).is_err());
        let (package, metadata) =
            stage_as(root, "unit", scratch.path(), [true, true], &BTreeMap::new())?;
        assert_eq!(metadata["server_script"][0], "server/*.lua");
        assert_eq!(metadata["shared_script"][0], "shared.lua");
        assert_eq!(metadata["server_export"][0], "Check");
        assert_eq!(package.files.len(), 1);
        assert!(package.files.contains_key("resource.rpf"));
        assert_eq!(
            fs::read(package.root.path().join("shared.lua"))?,
            b"\0private fixture"
        );
        assert_eq!(
            fs::read(package.root.path().join("server/main.lua"))?,
            b"\xffbinary fixture"
        );
        Ok(())
    }

    #[test]
    fn licensed_file_sets_are_copied_and_offered_without_server_code() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let root = source.path();
        let sets = "file_set 'extra' { 'a.txt', 'missing.txt' }\nserver_script 'main.lua'";
        fixture(root, sets)?;
        fs::write(root.join("a.txt"), "a")?;
        fs::write(root.join("main.lua"), "private")?;
        let staged = |kinds| stage_as(root, "unit", scratch.path(), kinds, &BTreeMap::new());
        let (package, metadata) = staged([true, true])?;
        assert_eq!(metadata["file_set"][0], "extra");
        assert_eq!(metadata["file_set_extra"][0], r#"["a.txt","missing.txt"]"#);
        assert!(package.files["extra.rpf"].ends_with("cache/files/unit/extra.rpf"));
        assert!(package.root.path().join("a.txt").is_file());
        fixture(
            root,
            "file_set 'extra' { 'main.lua' }\nserver_script 'main.lua'",
        )?;
        assert!(staged([true, true]).is_err());
        Ok(())
    }

    #[test]
    fn licensed_import_resolves_a_unique_staged_provider_and_limits_source_size() -> Result<()> {
        let library = tempfile::tempdir()?;
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        fs::write(
            library.path().join("fxmanifest.lua"),
            "provide 'common'\nfile 'init.lua'",
        )?;
        fs::write(library.path().join("init.lua"), "return true")?;
        fixture(
            source.path(),
            "dependency 'common'\nshared_script '@common/init.lua'",
        )?;
        let mut active = BTreeMap::new();
        let stage_library = |name| {
            stage_as(
                library.path(),
                name,
                scratch.path(),
                [false, true],
                &BTreeMap::new(),
            )
        };
        let consumer = |packages: &BTreeMap<String, Package>| {
            stage_as(
                source.path(),
                "unit",
                scratch.path(),
                [true, true],
                packages,
            )
        };
        active.insert("library".into(), stage_library("library")?.0);
        let (package, metadata) = consumer(&active)?;
        assert_eq!(metadata["dependency"][1], "library");
        assert_eq!(metadata["shared_script"][0], "@library/init.lua");
        assert!(!package.root.path().join("init.lua").exists());
        let elsewhere = ("library".to_owned(), library.path().to_owned());
        let imports = Imports::from([("common".to_owned(), elsewhere)]);
        let none = BTreeMap::new();
        let (_, metadata) = super::stage(
            source.path(),
            "unit",
            scratch.path(),
            true,
            true,
            &none,
            &imports,
        )?;
        assert_eq!(metadata["shared_script"][0], "@library/init.lua");
        assert_eq!(metadata["dependency"], serde_json::json!(["/assetpacks"]));
        active.insert("second".into(), stage_library("second")?.0);
        assert!(consumer(&active).is_err());
        active.insert("common".into(), stage_library("common")?.0);
        assert_eq!(consumer(&active)?.1["shared_script"][0], "@common/init.lua");
        File::create(active["common"].root.path().join("init.lua"))?
            .set_len(crate::scripting::MAX_SOURCE_BYTES + 1)?;
        assert!(consumer(&active).is_err());
        Ok(())
    }

    #[test]
    fn unmarked_library_can_publish_a_shared_import_also_loaded_by_its_server() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        fs::write(
            source.path().join("fxmanifest.lua"),
            "file 'shared.lua'\nserver_script 'shared.lua'",
        )?;
        fs::write(source.path().join("shared.lua"), "return true")?;
        let (_, metadata) = stage_as(
            source.path(),
            "library",
            scratch.path(),
            [false, true],
            &BTreeMap::new(),
        )?;
        assert_eq!(metadata["server_script"], metadata["file"]);
        Ok(())
    }

    #[test]
    fn lua_staging_rejects_missing_imports_mixed_runtimes_and_server_file_overlap() -> Result<()> {
        let source = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let root = source.path();
        fs::write(root.join("private.lua"), b"return true")?;
        fs::write(root.join("server.js"), b"")?;
        for entries in [
            "shared_script '@absent/init.lua'",
            "server_script '../private.lua'",
            "server_script 'server.js'",
            "server_script 'missing.lua'",
            "file '*.lua'\nserver_script 'private.lua'",
            "client_script 'PRIVATE.lua'\nserver_script 'private.lua'",
        ] {
            fixture(root, entries)?;
            assert!(
                stage_as(root, "unit", scratch.path(), [true, true], &BTreeMap::new()).is_err(),
                "{entries}"
            );
            assert!(
                stage_as(
                    root,
                    "unit",
                    scratch.path(),
                    [false, true],
                    &BTreeMap::new()
                )
                .is_err()
            );
        }
        assert_eq!(fs::read_dir(scratch.path())?.count(), 0);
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
