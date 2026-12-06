use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use axum::body::Bytes;
use serde_json::{Value, json};

use crate::{
    resources::{ResourceCatalog, ResourceDefinition},
    scripting::manifest,
};

use super::{ARCHIVE_NAME, PISTOL_RESOURCE, SPAWN_RESOURCE, package, sha1_hex};

const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESOURCE_BYTES: usize = 512 * 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_DEPTH: usize = 32;

#[derive(Default)]
pub(in crate::server) struct CustomResources(BTreeMap<String, Resource>);

struct Resource {
    archive: Bytes,
    streams: BTreeMap<String, Bytes>,
    configuration: Value,
}

impl CustomResources {
    pub(in crate::server) fn load(catalog: &ResourceCatalog, started: &[&str]) -> Result<Self> {
        let mut resources = BTreeMap::new();
        let mut remaining = MAX_RESOURCE_BYTES;
        for &name in started {
            let Some(definition) = catalog.resource(name) else {
                continue;
            };
            if matches!(
                name,
                SPAWN_RESOURCE | PISTOL_RESOURCE | "rust_onesync_probe"
            ) || definition
                .metadata
                .entries(b"server_only")
                .iter()
                .any(|value| {
                    [b"yes".as_slice(), b"true", b"1"]
                        .iter()
                        .any(|enabled| value.eq_ignore_ascii_case(enabled))
                })
            {
                continue;
            }
            let resource = build(name, definition, &mut remaining)
                .with_context(|| format!("could not package client resource {name:?}"))?;
            if let Some(resource) = resource {
                resources.insert(name.to_owned(), resource);
            }
        }
        Ok(Self(resources))
    }

    pub(super) fn configuration<'a>(
        &'a self,
        requested: &'a [&str],
    ) -> impl Iterator<Item = Value> + 'a {
        self.0
            .iter()
            .filter(move |(name, _)| requested.is_empty() || requested.contains(&name.as_str()))
            .map(|(_, resource)| resource.configuration.clone())
    }

    pub(super) fn download(&self, name: &str, file: &str) -> Option<Bytes> {
        let resource = self.0.get(name)?;
        if file == ARCHIVE_NAME {
            return Some(resource.archive.clone());
        }
        resource.streams.get(file).cloned()
    }
}

fn build(
    name: &str,
    definition: &ResourceDefinition,
    remaining: &mut usize,
) -> Result<Option<Resource>> {
    let root = &definition.root;
    let mut candidates = Vec::new();
    find_streams(root, &root.join("stream"), 0, &mut candidates)?;
    let client_files = [b"file".as_slice(), b"client_script", b"shared_script"];
    if candidates.is_empty()
        && client_files
            .iter()
            .all(|key| definition.metadata.entries(key).is_empty())
    {
        return Ok(None);
    }
    candidates.sort();
    let mut streams = BTreeMap::new();
    let mut stream_configuration = BTreeMap::new();
    let mut stream_names = BTreeSet::new();
    for path in candidates {
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("invalid stream file name")?;
        ensure!(
            stream_names.insert(file.to_ascii_lowercase()),
            "duplicate stream file {file:?}"
        );
        let bytes = checked_read(root, &path, remaining)?;
        stream_configuration.insert(file.to_owned(), stream_entry(&bytes)?);
        streams.insert(file.to_owned(), Bytes::from(bytes));
    }

    let manifest = if definition.metadata.entries(b"is_cfxv2").is_empty() {
        "__resource.lua"
    } else {
        "fxmanifest.lua"
    };
    let mut paths = BTreeSet::from([PathBuf::from(manifest)]);
    for key in client_files {
        for pattern in definition.metadata.entries(key) {
            let pattern = str::from_utf8(pattern).context("invalid client resource path")?;
            if !pattern.starts_with('@') {
                paths.extend(manifest::file_paths(root, pattern)?);
                ensure!(paths.len() <= MAX_FILES, "too many archive files");
            }
        }
    }
    let mut files = BTreeMap::new();
    for path in paths {
        if path.starts_with("stream") && stream_extension(&path) {
            continue;
        }
        ensure!(
            path.components().count() <= MAX_DEPTH,
            "archive path is too deep"
        );
        let filename = path
            .to_str()
            .context("invalid archive path")?
            .replace('\\', "/");
        files.insert(filename, checked_read(root, &root.join(path), remaining)?);
    }
    let (archive, hash) = package(
        files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
    );
    Ok(Some(Resource {
        archive,
        streams,
        configuration: json!({
            "name": name,
            "files": { (ARCHIVE_NAME): hash },
            "streamFiles": stream_configuration,
        }),
    }))
}

fn find_streams(
    root: &Path,
    directory: &Path,
    depth: usize,
    streams: &mut Vec<PathBuf>,
) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "stream path is too deep");
    let metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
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
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            find_streams(root, &path, depth + 1, streams)?;
        } else if kind.is_file() && stream_extension(&path) {
            ensure!(streams.len() < MAX_FILES, "too many stream files");
            streams.push(path);
        }
    }
    Ok(())
}

fn stream_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "ydd" | "ytd" | "ymt" | "yft" | "ydr" | "ybn" | "ycd" | "ytyp"
            )
        })
}

fn checked_read(root: &Path, path: &Path, remaining: &mut usize) -> Result<Vec<u8>> {
    let resolved = path
        .canonicalize()
        .with_context(|| format!("could not resolve {}", path.display()))?;
    ensure!(resolved.starts_with(root), "file is outside its resource");
    let limit = MAX_FILE_BYTES.min(*remaining);
    let file = fs::File::open(&resolved)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit as u64,
        "invalid or oversized resource file {}",
        path.display()
    );
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "resource file exceeds the download budget"
    );
    *remaining -= bytes.len();
    Ok(bytes)
}

fn stream_entry(bytes: &[u8]) -> Result<Value> {
    let hash = sha1_hex(bytes);
    let mut entry = json!({ "size": bytes.len(), "hash": hash });
    if bytes.starts_with(b"RSC7") {
        let header = bytes.get(..16).context("truncated RSC7 header")?;
        let value =
            |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
        entry["rscVersion"] = value(4).into();
        entry["rscPagesVirtual"] = value(8).into();
        entry["rscPagesPhysical"] = value(12).into();
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_client_scripts_without_streamed_assets() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("client_scripts");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nclient_script 'main.lua'",
        )?;
        fs::write(root.join("main.lua"), "return 'client-script-probe'")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let custom = CustomResources::load(&catalog, &["client_scripts"])?;
        let config = custom.configuration(&[]).next().unwrap();
        assert_eq!(config["name"], "client_scripts");
        assert_eq!(config["streamFiles"], json!({}));
        let archive = custom.download("client_scripts", ARCHIVE_NAME).unwrap();
        assert!(
            archive
                .windows(b"client-script-probe".len())
                .any(|bytes| bytes == b"client-script-probe")
        );
        Ok(())
    }

    #[test]
    fn packages_vehicle_metadata_and_publishes_stream_hashes() -> Result<()> {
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
        let custom = CustomResources::load(&catalog, &["vehicles"])?;
        let resource = custom.configuration(&["vehicles"]).next().unwrap();
        let stream = &resource["streamFiles"]["demo.yft"];
        assert_eq!(stream["hash"], sha1_hex(&asset));
        assert_eq!(stream["size"], 16);
        assert_eq!(stream["rscVersion"], 165);
        assert_eq!(stream["rscPagesVirtual"], 1);
        assert_eq!(stream["rscPagesPhysical"], 2);
        assert_eq!(
            custom.download("vehicles", "demo.yft").unwrap().as_ref(),
            asset.as_slice()
        );
        assert!(custom.download("vehicles", "stream/demo.yft").is_none());
        assert!(custom.configuration(&["other"]).next().is_none());
        let archive = custom.download("vehicles", ARCHIVE_NAME).unwrap();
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
