mod custom;

use std::{collections::BTreeMap, sync::LazyLock};

use axum::body::Bytes;
use serde::Serialize;
use serde_json::value::RawValue;
use sha1::{Digest, Sha1};

pub(crate) use custom::{Content, CustomResources};

pub(super) const SPAWN_RESOURCE: &str = "rust_spawn";
const BLIP_RESOURCE: &str = "rust_blips";
const FOG_RESOURCE: &str = "rust_fog";
static FOG_ARCHIVE: LazyLock<(Bytes, String)> = LazyLock::new(|| {
    archive([
        (
            "fxmanifest.lua",
            b"fx_version 'cerulean'\ngame 'gta5'\nclient_script 'camera.lua'\n",
        ),
        ("camera.lua", include_bytes!("client_resources/camera.lua")),
    ])
});
static BLIP_ARCHIVE: LazyLock<(Bytes, String)> = LazyLock::new(|| {
    archive([
        (
            "fxmanifest.lua",
            b"fx_version 'cerulean'\ngame 'gta5'\nclient_script 'blips.lua'\n",
        ),
        ("blips.lua", include_bytes!("client_resources/blips.lua")),
    ])
});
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
    package(BTreeMap::from(files))
}

fn package<K: AsRef<str>, V: AsRef<[u8]>>(files: BTreeMap<K, V>) -> (Bytes, String) {
    let mut archive = rpf2_header(
        files
            .iter()
            .map(|(name, data)| (name.as_ref(), data.as_ref().len())),
    );
    for contents in files.into_values() {
        archive.extend_from_slice(contents.as_ref());
        archive.resize(archive.len().next_multiple_of(SECTOR_SIZE), 0);
    }
    let hash = sha1_hex(&archive);
    (Bytes::from(archive), hash)
}

fn sha1_hex(bytes: &[u8]) -> String {
    StreamHash::of(bytes).as_str().to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct StreamHash([u8; 40]);

impl StreamHash {
    fn of(bytes: &[u8]) -> Self {
        Self::from_digest(Sha1::digest(bytes).into())
    }

    fn from_digest(digest: [u8; 20]) -> Self {
        const HEX: &[u8] = b"0123456789abcdef";
        let mut bytes = [0; 40];
        for (pair, byte) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(digest) {
            *pair = [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]];
        }
        Self(bytes)
    }

    fn as_str(&self) -> &str {
        str::from_utf8(&self.0).expect("ASCII SHA-1")
    }
}

impl Serialize for StreamHash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for StreamHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let hash = <&str>::deserialize(deserializer)?;
        hash.as_bytes()
            .try_into()
            .ok()
            .filter(|value: &[u8; 40]| value.iter().all(u8::is_ascii_hexdigit))
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("invalid stream SHA-1"))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Configuration {
    file_server: String,
    resources: Vec<Package>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    #[serde(skip_serializing_if = "Option::is_none")]
    file_server: Option<String>,
    files: BTreeMap<&'static str, String>,
    name: String,
    #[serde(serialize_with = "serialize_stream_files")]
    stream_files: Bytes,
}

fn serialize_stream_files<S: serde::Serializer>(
    bytes: &[u8],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde_json::from_slice::<&RawValue>(bytes)
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
}

impl Configuration {
    fn encode(&self) -> serde_json::Result<Bytes> {
        let capacity = self
            .resources
            .iter()
            .map(|p| {
                p.stream_files.len()
                    + p.name.len()
                    + p.file_server.as_ref().map_or(0, String::len)
                    + 128
            })
            .sum::<usize>();
        let mut body = Vec::with_capacity(capacity + self.file_server.len() + 64);
        body.extend_from_slice(br#"{"fileServer":"#);
        serde_json::to_writer(&mut body, &self.file_server)?;
        body.extend_from_slice(br#","resources":["#);
        for (index, package) in self.resources.iter().enumerate() {
            if index != 0 {
                body.push(b',');
            }
            body.push(b'{');
            if let Some(server) = &package.file_server {
                body.extend_from_slice(br#""fileServer":"#);
                serde_json::to_writer(&mut body, server)?;
                body.push(b',');
            }
            body.extend_from_slice(br#""files":"#);
            serde_json::to_writer(&mut body, &package.files)?;
            body.extend_from_slice(br#","name":"#);
            serde_json::to_writer(&mut body, &package.name)?;
            body.extend_from_slice(br#","streamFiles":"#);
            body.extend_from_slice(&package.stream_files);
            body.push(b'}');
        }
        body.extend_from_slice(b"]}\r\n");
        Ok(body.into())
    }
}

impl Package {
    fn new(name: &str, hash: String, streams: Box<RawValue>) -> Self {
        let text: Box<str> = streams.into();
        Self {
            file_server: None,
            files: BTreeMap::from([(ARCHIVE_NAME, hash)]),
            name: name.to_owned(),
            stream_files: custom::snapshot_bytes(Bytes::from(String::from(text))),
        }
    }
}

#[derive(Default)]
struct Responses {
    full: Option<CachedResponse>,
    single: Option<CachedResponse>,
}

struct CachedResponse {
    file_server: String,
    onesync: bool,
    filter: String,
    body: Bytes,
}

pub(super) fn configuration_body(
    file_server: &str,
    filter: Option<&str>,
    onesync: bool,
    custom: &CustomResources,
    mappings: &crate::config::FileServers,
) -> Bytes {
    let name = filter.unwrap_or_default();
    let cacheable = name.len() <= 256 && !name.contains(';') && mappings.entries().next().is_none();
    if cacheable {
        let responses = custom.responses.lock().unwrap_or_else(|e| e.into_inner());
        let slot = if name.is_empty() {
            &responses.full
        } else {
            &responses.single
        };
        if let Some(hit) = slot
            && hit.filter == name
            && hit.onesync == onesync
            && hit.file_server == file_server
        {
            return hit.body.clone();
        }
    }
    let document = configuration(file_server, filter, onesync, custom, mappings);
    let body = document
        .encode()
        .expect("serializable resource configuration");
    if cacheable && !document.resources.is_empty() && body.len() <= 8 * 1024 * 1024 {
        let mut responses = custom.responses.lock().unwrap_or_else(|e| e.into_inner());
        let slot = if name.is_empty() {
            &mut responses.full
        } else {
            &mut responses.single
        };
        *slot = Some(CachedResponse {
            filter: name.to_owned(),
            file_server: file_server.to_owned(),
            onesync,
            body: body.clone(),
        });
    }
    body
}

pub(super) fn configuration(
    file_server: &str,
    filter: Option<&str>,
    onesync: bool,
    custom: &CustomResources,
    mappings: &crate::config::FileServers,
) -> Configuration {
    let requested = filter
        .unwrap_or_default()
        .split(';')
        .take_while(|name| !name.is_empty());
    let requested = requested.collect::<Vec<_>>();
    let packaged = [
        (SPAWN_RESOURCE, &SPAWN_ARCHIVE),
        (PISTOL_RESOURCE, &PISTOL_ARCHIVE),
        (BLIP_RESOURCE, &BLIP_ARCHIVE),
        (FOG_RESOURCE, &FOG_ARCHIVE),
        #[cfg(feature = "live-onesync-probe")]
        (PROBE_RESOURCE, &PROBE_ARCHIVE),
    ];
    let resources = packaged
        .into_iter()
        .filter(|(name, _)| match *name {
            BLIP_RESOURCE => onesync,
            FOG_RESOURCE => onesync && custom.fog_camera,
            PISTOL_RESOURCE => onesync && !custom.custom_only,
            _ => !custom.custom_only,
        })
        .filter(|(name, _)| requested.is_empty() || requested.contains(name))
        .map(|(name, archive)| {
            Package::new(
                name,
                archive.1.clone(),
                RawValue::from_string("{}".into()).expect("empty stream map"),
            )
        })
        .chain(custom.configuration(&requested))
        .map(|mut resource| {
            resource.file_server = mappings.url(&resource.name).map(str::to_owned);
            resource
        })
        .collect();
    Configuration {
        file_server: file_server.to_owned(),
        resources,
    }
}

#[cfg(test)]
fn download(resource: &str, file: &str, custom: &CustomResources) -> Option<Content> {
    Some(download_with_hash(resource, file, custom)?.0)
}

pub(super) fn download_with_hash<'a>(
    resource: &str,
    file: &str,
    custom: &'a CustomResources,
) -> Option<(Content, Option<&'a str>)> {
    if let Some(content) = custom.download_with_hash(resource, file) {
        return Some(content);
    }
    if resource == BLIP_RESOURCE && file == ARCHIVE_NAME {
        return Some(built_in(&BLIP_ARCHIVE));
    }
    if resource == FOG_RESOURCE && custom.fog_camera && file == ARCHIVE_NAME {
        return Some(built_in(&FOG_ARCHIVE));
    }
    if custom.custom_only || file != ARCHIVE_NAME {
        return None;
    }
    match resource {
        SPAWN_RESOURCE => Some(built_in(&SPAWN_ARCHIVE)),
        PISTOL_RESOURCE => Some(built_in(&PISTOL_ARCHIVE)),
        #[cfg(feature = "live-onesync-probe")]
        PROBE_RESOURCE => Some(built_in(&PROBE_ARCHIVE)),
        _ => None,
    }
}

fn built_in((bytes, hash): &'static (Bytes, String)) -> (Content, Option<&'static str>) {
    (Content::Memory(bytes.clone()), Some(hash))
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

fn rpf2_header<'a>(files: impl Iterator<Item = (&'a str, usize)>) -> Vec<u8> {
    let mut directory = BTreeMap::new();
    let mut offset = 0;
    for (name, size) in files {
        insert_file(&mut directory, name, size, offset);
        offset += size.next_multiple_of(SECTOR_SIZE);
    }
    let root = ArchiveNode::Directory(directory);
    let mut entries = vec![ArchiveEntry::new("/", &root)];
    let mut names = Vec::new();
    lay_out_entries(&mut entries, &mut names, 0);
    let entry_count = entries.len();
    let entry_size = 4 * size_of::<u32>();
    let files_offset =
        (SECTOR_SIZE + entry_count * entry_size + names.len()).next_multiple_of(SECTOR_SIZE);

    let mut archive = Vec::with_capacity(files_offset + offset);
    archive.extend_from_slice(b"RPF2");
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
    archive
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn stream_hashes_keep_the_cache_format_and_validate_digests() {
        let expected = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let hash = StreamHash::of(b"abc");
        assert_eq!(hash.as_str(), expected);
        let encoded = serde_json::to_string(&hash).unwrap();
        assert_eq!(encoded, format!("\"{expected}\""));
        assert_eq!(serde_json::from_str::<StreamHash>(&encoded).unwrap(), hash);
        for invalid in [expected[..39].to_owned(), "x".repeat(40), "é".repeat(20)] {
            let encoded = serde_json::to_string(&invalid).unwrap();
            assert!(serde_json::from_str::<StreamHash>(&encoded).is_err());
        }
    }

    #[test]
    fn large_stream_lists_match_serde_after_resource_release() {
        let filename = "衣服\"\\\n.ytd";
        let stream = json!({ filename: { "hash": "a".repeat(1024 * 1024) } });
        let mut package = Package::new(
            "clothes\n\"",
            "abc".into(),
            serde_json::value::to_raw_value(&stream).unwrap(),
        );
        assert!(package.stream_files.len() > 1024 * 1024);
        package.file_server = Some("https://cdn.invalid/\"models\\".into());
        let mut document = Configuration {
            file_server: "http://localhost/\"test\"".into(),
            resources: Vec::new(),
        };
        assert_eq!(
            document.encode().unwrap(),
            format!("{}\r\n", serde_json::to_string(&document).unwrap())
        );
        document.resources.push(Package::new(
            "empty",
            "abc".into(),
            RawValue::from_string("{}".into()).unwrap(),
        ));
        document.resources.push(package.clone());
        drop(package);
        let body = document.encode().unwrap();
        let expected = serde_json::to_string(&document).unwrap();
        drop(document);
        assert_eq!(body, format!("{expected}\r\n"));
        let decoded: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(decoded["resources"][1]["streamFiles"], stream);
    }

    fn configuration(
        file_server: &str,
        filter: Option<&str>,
        onesync: bool,
        custom: &CustomResources,
        mappings: &crate::config::FileServers,
    ) -> Value {
        serde_json::to_value(super::configuration(
            file_server,
            filter,
            onesync,
            custom,
            mappings,
        ))
        .unwrap()
    }

    #[test]
    fn fog_appearance_only_resets_new_visible_remote_peds() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        lua.load(
            r#"
source, now, remote, alpha, scans = 65535, 10, 0, 9, 0
threads = {}
function CreateThread(fn) threads[#threads+1] = coroutine.wrap(fn) end
Wait = coroutine.yield
function RegisterNetEvent(name, fn) toggle = fn end
function PlayerId() return 1 end
function GetGameTimer() return now end
function GetNumberOfPlayers() return (remote ~= 0 or joining) and 2 or 1 end
function GetActivePlayers()
    scans = scans + 1
    return GetNumberOfPlayers() == 1 and {1} or {1,2}
end
function GetPlayerPed(i) assert(i==2) return remote end
function DoesEntityExist(ped) return ped == remote and ped ~= 0 end
function GetEntityAlpha(ped) return alpha end
function SetEntityAlpha(ped, value, skin) assert(ped==remote and not skin) alpha = value end
function IsEntityVisible(ped) return not hidden end
function NetworkIsEntityFading(ped) return fading end
function NetworkIsPlayerFading(i) return playerFade end
"#,
        )
        .exec()?;
        lua.load(include_str!("client_resources/camera.lua"))
            .exec()?;
        lua.load(
            r#"
local scan = threads[1]
assert(scan()==200)
toggle(true)
assert(scan()==0 and #threads==2)
remote = 22
assert(scan()==0 and alpha==255)
alpha, hidden = 80, true
assert(scan()==0 and alpha==80)
hidden, fading = false, true
assert(scan()==0 and alpha==80)
fading, playerFade = false, true
assert(scan()==0 and alpha==80)
alpha, playerFade = 0, false
assert(scan()==0 and alpha==0)
alpha, now = 55, 510
assert(scan()==0 and alpha==55)
remote, now = 0, 520
assert(scan()==0 and alpha==55)
remote, now = 22, 530
assert(scan()==0 and alpha==255)
toggle(false)
toggle(true)
alpha = 75
assert(scan()==0 and alpha==255)
remote, now = 0, 540
assert(scan()==0)
joining, now = true, 550
assert(scan()==0)
local before = scans
for time = 551, 610 do
    now = time
    assert(scan()==0 and scans==before)
end
alpha, joining = 75, false
remote, now = 33, 620
assert(scan()==0 and alpha==255)
alpha, now = 65, 1100
assert(scan()==0 and alpha==255)
alpha, now = 65, 1120
assert(scan()==0 and alpha==65)
toggle(false)
alpha = 55
assert(scan()==200 and alpha==55)
"#,
        )
        .exec()
    }

    #[test]
    fn fog_camera_package_tracks_rendered_offsets_and_pauses_when_disabled() -> mlua::Result<()> {
        let mut custom = CustomResources::new(std::path::Path::new("."), false);
        let mappings = crate::config::FileServers::default();
        assert!(download(FOG_RESOURCE, ARCHIVE_NAME, &custom).is_none());
        custom.fog_camera = true;
        let document = configuration("", Some(FOG_RESOURCE), true, &custom, &mappings);
        assert_eq!(document["resources"][0]["name"], FOG_RESOURCE);
        assert!(download(FOG_RESOURCE, ARCHIVE_NAME, &custom).is_some());
        assert_eq!(
            configuration("", None, false, &custom, &mappings)["resources"],
            json!([])
        );
        let lua = mlua::Lua::new();
        lua.load(
            r#"
source = 65535
now, car, height = 0, 0, 13
sent = {}
local mt = {}
function point(x,y,z) return setmetatable({x=x,y=y,z=z},mt) end
function mt.__sub(a,b) return point(a.x-b.x,a.y-b.y,a.z-b.z) end
function mt.__len(a) return math.sqrt(a.x*a.x+a.y*a.y+a.z*a.z) end
function RegisterNetEvent(name, fn) assert(name=='rust_fog:enabled') toggle=fn end
function TriggerServerEvent(...) sent[#sent+1] = {...} end
function CreateThread(fn) tick=coroutine.wrap(fn) end
Wait = coroutine.yield
function PlayerPedId() return 7 end
function GetVehiclePedIsIn(ped,last) assert(ped==7 and not last) return car end
function NetworkGetEntityIsNetworked(entity) return entity==10 end
function NetworkGetNetworkIdFromEntity(entity) assert(entity==10) return 55 end
function GetEntityCoords(id) return point(id,0,10) end
function GetFinalRenderedCamCoord() return point(8,2,height) end
function GetGameTimer() return now end
"#,
        )
        .exec()?;
        lua.load(include_str!("client_resources/camera.lua"))
            .exec()?;
        lua.load(
            r#"
assert(tick()==200 and sent[1][1]=='rust_fog:ready')
source=0
toggle(true)
assert(tick()==200 and #sent==1)
source=65535
toggle(true)
assert(tick()==15 and table.concat(sent[2],',')=='rust_fog:camera,-1,1,2,3')
now=50
tick()
assert(#sent==2)
now=250
tick()
assert(#sent==3)
car=10
tick()
assert(table.concat(sent[4],',')=='rust_fog:camera,55,-2,2,3')
now=283
height=14
tick()
assert(sent[5][5]==4)
car=20
tick()
toggle(false)
assert(tick()==200 and #sent==5)
"#,
        )
        .exec()
    }

    #[test]
    fn blip_client_keeps_coincident_markers_separate_across_replays() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        lua.load(
            r#"
source = 65535
local serial = 0
active = {}
function RegisterNetEvent(name, fn) apply = fn end
function AddEventHandler(name, fn) stop = fn end
function GetCurrentResourceName() return 'rust_blips' end
function CreateThread(fn) end
function DoesBlipExist(id) return active[id] ~= nil end
function RemoveBlip(id) assert(active[id]) active[id] = nil end
function SetBlipSprite(id, sprite) assert(active[id]) active[id] = sprite end
function AddBlipForCoord(x,y,z)
    assert(x == 10 and y == 20 and z == 30)
    serial = serial + 1
    active[serial] = true
    return serial
end
"#,
        )
        .exec()?;
        lua.load(include_str!("client_resources/blips.lua"))
            .exec()?;
        lua.load(
            r#"
local point = {10,20,30}
apply(3,'coord',point)
apply(4,'coord',point)
apply(4,'coord',point)
apply(4,'sprite',280)
assert(active[1] and active[2] == 280 and not active[3])
source = 0
apply(4,'remove')
assert(active[2])
source = 65535
apply(3,'remove')
apply(3,'remove')
assert(not active[1] and active[2])
apply(4,'remove')
assert(next(active) == nil)
apply(5,'coord',point)
stop('other')
assert(active[3])
stop('rust_blips')
assert(next(active) == nil)
"#,
        )
        .exec()
    }

    #[test]
    fn external_game_mode_omits_local_demo_packages_and_downloads() {
        let custom = CustomResources::new(std::path::Path::new("."), false);
        let mappings = crate::config::FileServers::default();
        let packages = configuration("http://127.0.0.1/files", None, true, &custom, &mappings);
        assert_eq!(packages["resources"].as_array().unwrap().len(), 1);
        assert_eq!(packages["resources"][0]["name"], BLIP_RESOURCE);
        assert!(download(BLIP_RESOURCE, ARCHIVE_NAME, &custom).is_some());
        assert_eq!(
            configuration("", None, false, &custom, &mappings)["resources"],
            json!([])
        );
        for filter in [Some(PISTOL_RESOURCE), Some(SPAWN_RESOURCE)] {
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
    async fn built_in_archives_validate_if_range_with_their_advertised_hash() {
        use axum::http::{HeaderMap, StatusCode, header};

        let custom = CustomResources::default();
        for (name, archive) in [
            (SPAWN_RESOURCE, &SPAWN_ARCHIVE),
            (PISTOL_RESOURCE, &PISTOL_ARCHIVE),
            (BLIP_RESOURCE, &BLIP_ARCHIVE),
        ] {
            let tag = format!("\"{}\"", archive.1);
            for (condition, status) in [
                (tag.as_str(), StatusCode::PARTIAL_CONTENT),
                ("\"stale\"", StatusCode::OK),
            ] {
                let mut headers = HeaderMap::new();
                headers.insert(header::RANGE, "bytes=4-7".parse().unwrap());
                headers.insert(header::IF_RANGE, condition.parse().unwrap());
                let (content, hash) = download_with_hash(name, ARCHIVE_NAME, &custom).unwrap();
                let response = content.serve(&headers, hash);
                assert_eq!(response.status(), status, "{name}");
                assert_eq!(response.headers()[header::ETAG], tag, "{name}");
                let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                let expected = if status == StatusCode::OK {
                    &archive.0[..]
                } else {
                    &archive.0[4..8]
                };
                assert_eq!(body, expected, "{name}");
            }
        }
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
