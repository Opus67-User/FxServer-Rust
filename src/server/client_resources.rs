mod custom;

use std::{collections::BTreeMap, fmt::Write, sync::LazyLock};

use axum::body::Bytes;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

pub(crate) use custom::{Content, CustomResources};

pub(super) const SPAWN_RESOURCE: &str = "rust_spawn";
const PISTOL_RESOURCE: &str = "rust_pistol";
const ARCHIVE_NAME: &str = "resource.rpf";
const SECTOR_SIZE: usize = 2048;
const SPAWN_FILES: [(&str, &[u8]); 2] = [
    (
        "fxmanifest.lua",
        include_bytes!("client_resources/fxmanifest.lua"),
    ),
    ("spawn.lua", include_bytes!("client_resources/spawn.lua")),
];
static SPAWN_ARCHIVE: LazyLock<(Bytes, String)> = LazyLock::new(|| archive(SPAWN_FILES));
static PISTOL_ARCHIVE: LazyLock<(Bytes, String)> = LazyLock::new(|| {
    archive([
        (
            "fxmanifest.lua",
            include_bytes!("client_resources/pistol/fxmanifest.lua"),
        ),
        (
            "pistol.lua",
            include_bytes!("client_resources/pistol/pistol.lua"),
        ),
    ])
});
#[cfg(feature = "live-onesync-probe")]
const PROBE_RESOURCE: &str = "rust_onesync_probe";
#[cfg(feature = "live-onesync-probe")]
static PROBE_ARCHIVE: LazyLock<(Bytes, String)> = LazyLock::new(|| {
    archive([
        (
            "fxmanifest.lua",
            include_bytes!("../../tests/fixtures/local_onesync/fxmanifest.lua"),
        ),
        (
            "probe.lua",
            include_bytes!("../../tests/fixtures/local_onesync/probe.lua"),
        ),
    ])
});

fn archive<const N: usize>(files: [(&str, &[u8]); N]) -> (Bytes, String) {
    package(files)
}

fn package<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> (Bytes, String) {
    let archive = rpf2(files);
    let hash = sha1_hex(&archive);
    (Bytes::from(archive), hash)
}

fn sha1_hex(bytes: &[u8]) -> String {
    let mut hash = String::with_capacity(40);
    for byte in Sha1::digest(bytes) {
        write!(&mut hash, "{byte:02x}").expect("writing to a String never fails");
    }
    hash
}

pub(super) fn configuration(
    file_server: &str,
    filter: Option<&str>,
    onesync: bool,
    custom: &CustomResources,
    mappings: &crate::config::FileServers,
) -> Value {
    let requested = filter
        .unwrap_or_default()
        .split(';')
        .take_while(|name| !name.is_empty());
    let requested = requested.collect::<Vec<_>>();
    let packaged = [
        (SPAWN_RESOURCE, &SPAWN_ARCHIVE),
        (PISTOL_RESOURCE, &PISTOL_ARCHIVE),
        #[cfg(feature = "live-onesync-probe")]
        (PROBE_RESOURCE, &PROBE_ARCHIVE),
    ];
    let resources = packaged
        .into_iter()
        .filter(|_| !custom.custom_only)
        .filter(|(name, _)| *name != PISTOL_RESOURCE || onesync)
        .filter(|(name, _)| requested.is_empty() || requested.contains(name))
        .map(|(name, archive)| {
            json!({
                "name": name,
                "files": { (ARCHIVE_NAME): &archive.1 },
                "streamFiles": {},
            })
        })
        .chain(custom.configuration(&requested))
        .map(|mut resource| {
            if let Some(url) = resource["name"]
                .as_str()
                .and_then(|name| mappings.url(name))
            {
                resource["fileServer"] = Value::String(url.to_owned());
            }
            resource
        })
        .collect::<Vec<_>>();
    json!({ "fileServer": file_server, "resources": resources })
}

pub(super) fn download(resource: &str, file: &str, custom: &CustomResources) -> Option<Content> {
    if let Some(content) = custom.download(resource, file) {
        return Some(content);
    }
    if custom.custom_only || file != ARCHIVE_NAME {
        return None;
    }
    match resource {
        SPAWN_RESOURCE => Some(Content::Memory(SPAWN_ARCHIVE.0.clone())),
        PISTOL_RESOURCE => Some(Content::Memory(PISTOL_ARCHIVE.0.clone())),
        #[cfg(feature = "live-onesync-probe")]
        PROBE_RESOURCE => Some(Content::Memory(PROBE_ARCHIVE.0.clone())),
        _ => None,
    }
}

enum ArchiveNode<'a> {
    File { size: usize, offset: usize },
    Directory(BTreeMap<&'a str, ArchiveNode<'a>>),
}

struct ArchiveEntry<'a> {
    name: &'a str,
    node: &'a ArchiveNode<'a>,
    name_offset: usize,
    first_child: usize,
}

impl<'a> ArchiveEntry<'a> {
    fn new(name: &'a str, node: &'a ArchiveNode<'a>) -> Self {
        Self {
            name,
            node,
            name_offset: 0,
            first_child: 0,
        }
    }
}

fn insert_file<'a>(
    directory: &mut BTreeMap<&'a str, ArchiveNode<'a>>,
    path: &'a str,
    size: usize,
    offset: usize,
) {
    if let Some((parent, rest)) = path.split_once('/') {
        let ArchiveNode::Directory(child) = directory
            .entry(parent)
            .or_insert_with(|| ArchiveNode::Directory(BTreeMap::new()))
        else {
            unreachable!("resource member paths refer to real files")
        };
        insert_file(child, rest, size, offset);
    } else {
        directory.insert(path, ArchiveNode::File { size, offset });
    }
}

fn lay_out_entries<'a>(entries: &mut Vec<ArchiveEntry<'a>>, names: &mut Vec<u8>, index: usize) {
    let entry = &mut entries[index];
    entry.name_offset = names.len();
    names.extend_from_slice(entry.name.as_bytes());
    names.push(0);
    if let ArchiveNode::Directory(children) = entry.node {
        let first = entries.len();
        entries[index].first_child = first;
        entries.extend(
            children
                .iter()
                .map(|(name, node)| ArchiveEntry::new(name, node)),
        );
        let end = entries.len();
        for child in first..end {
            lay_out_entries(entries, names, child);
        }
    }
}

fn rpf2<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let files: BTreeMap<_, _> = files.into_iter().collect();
    let mut directory = BTreeMap::new();
    let mut offset = 0;
    for (name, contents) in &files {
        insert_file(&mut directory, name, contents.len(), offset);
        offset += contents.len().next_multiple_of(SECTOR_SIZE);
    }
    let root = ArchiveNode::Directory(directory);
    let mut entries = vec![ArchiveEntry::new("/", &root)];
    let mut names = Vec::new();
    lay_out_entries(&mut entries, &mut names, 0);
    let entry_count = entries.len();
    let entry_size = 4 * size_of::<u32>();
    let files_offset =
        (SECTOR_SIZE + entry_count * entry_size + names.len()).next_multiple_of(SECTOR_SIZE);

    let mut archive = b"RPF2".to_vec();
    for word in [files_offset as u32, entry_count as u32, 0, 0] {
        archive.extend_from_slice(&word.to_le_bytes());
    }
    archive.resize(SECTOR_SIZE, 0);

    for entry in entries {
        let fields = match entry.node {
            ArchiveNode::Directory(children) => [
                children.len() as u32,
                0x8000_0000 | entry.first_child as u32,
                children.len() as u32,
            ],
            ArchiveNode::File { size, offset } => {
                [*size as u32, (files_offset + offset) as u32, *size as u32]
            }
        };
        for word in [entry.name_offset as u32].into_iter().chain(fields) {
            archive.extend_from_slice(&word.to_le_bytes());
        }
    }
    archive.extend_from_slice(&names);
    archive.resize(files_offset, 0);
    for contents in files.into_values() {
        archive.extend_from_slice(contents);
        archive.resize(archive.len().next_multiple_of(SECTOR_SIZE), 0);
    }
    archive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_game_mode_omits_local_demo_packages_and_downloads() {
        let custom = CustomResources::new(std::path::Path::new("."), false);
        let mappings = crate::config::FileServers::default();
        for filter in [None, Some(SPAWN_RESOURCE)] {
            let response =
                configuration("http://127.0.0.1/files", filter, true, &custom, &mappings);
            assert_eq!(response["resources"], json!([]));
        }
        assert!(download(SPAWN_RESOURCE, ARCHIVE_NAME, &custom).is_none());
    }

    #[tokio::test]
    async fn configuration_hash_matches_the_archive_and_filters_use_stock_empty_segments() {
        let file_server = "http://127.0.0.1:30120/files";
        let custom = CustomResources::default();
        let mappings = crate::config::FileServers::default();
        let response = configuration(file_server, None, false, &custom, &mappings);
        let archive = download(SPAWN_RESOURCE, ARCHIVE_NAME, &CustomResources::default())
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(response["fileServer"], file_server);
        assert_eq!(response["resources"][0]["name"], SPAWN_RESOURCE);
        let hash = response["resources"][0]["files"][ARCHIVE_NAME]
            .as_str()
            .unwrap();
        let digest = hash
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(hash.len(), 40);
        assert_eq!(digest, Sha1::digest(&archive).as_slice());
        assert_eq!(
            configuration(file_server, Some(""), false, &custom, &mappings),
            response
        );
        assert_eq!(
            configuration(file_server, Some(";other"), false, &custom, &mappings),
            response
        );
        assert_eq!(
            configuration(
                file_server,
                Some("other;rust_spawn"),
                false,
                &custom,
                &mappings,
            )["resources"],
            json!([response["resources"][0]])
        );
        assert_eq!(
            configuration(
                file_server,
                Some("other;;rust_spawn"),
                false,
                &custom,
                &mappings,
            )["resources"],
            json!([])
        );
        assert_eq!(
            configuration(
                file_server,
                Some(PISTOL_RESOURCE),
                false,
                &custom,
                &mappings
            )["resources"],
            json!([])
        );
        assert_eq!(
            configuration(file_server, Some(PISTOL_RESOURCE), true, &custom, &mappings)["resources"]
                [0]["name"],
            PISTOL_RESOURCE
        );
        assert!(download("example", ARCHIVE_NAME, &CustomResources::default()).is_none());
        assert!(
            download(
                SPAWN_RESOURCE,
                "../resource.rpf",
                &CustomResources::default()
            )
            .is_none()
        );
        assert!(download(SPAWN_RESOURCE, "spawn.lua", &CustomResources::default()).is_none());
    }

    #[tokio::test]
    async fn archive_contains_two_sorted_unencrypted_lua_files() {
        let archive = download(SPAWN_RESOURCE, ARCHIVE_NAME, &CustomResources::default())
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let field = |offset| u32::from_le_bytes(archive[offset..offset + 4].try_into().unwrap());
        assert_eq!(&archive[..4], b"RPF2");
        assert_eq!(field(4), 4096);
        assert_eq!(field(8), 3);
        assert_eq!(field(16), 0);
        assert_eq!(field(2048), 0);
        assert_eq!(field(2052), 2);
        assert_eq!(field(2056), 0x8000_0001);
        assert_eq!(field(2060), 2);
        for (index, (name, contents)) in SPAWN_FILES.into_iter().enumerate() {
            let entry = 2048 + 16 * (index + 1);
            let name_offset = 2096 + field(entry) as usize;
            let size = field(entry + 4) as usize;
            let offset = field(entry + 8) as usize;
            assert_eq!(field(entry + 12) as usize, size);
            assert_eq!(archive[name_offset + name.len()], 0);
            assert_eq!(
                &archive[name_offset..name_offset + name.len()],
                name.as_bytes()
            );
            assert_eq!(offset % 2048, 0);
            assert_eq!(&archive[offset..offset + size], contents);
            mlua::Lua::new().load(contents).into_function().unwrap();
        }
    }
}
