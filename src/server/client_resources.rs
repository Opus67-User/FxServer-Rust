mod custom;

use std::{collections::BTreeMap, sync::LazyLock};

use axum::body::Bytes;
use serde::Serialize;
use serde_json::value::RawValue;
use sha1::{Digest, Sha1};

pub(crate) use custom::{Asset, ChangedStreams, CustomResources, Prepared};

type Archive = (Bytes, String);
type Script = (&'static str, &'static [u8]);

pub(super) const CLIENT_RESOURCE: &str = "rust_client";
const ARCHIVE_NAME: &str = "resource.rpf";
const SECTOR_SIZE: usize = 2048;

static CLIENT_ARCHIVE: LazyLock<Archive> = LazyLock::new(|| {
    package_scripts(&[("client.lua", include_bytes!("client_resources/client.lua"))])
});

fn package_scripts(scripts: &[Script]) -> Archive {
    let mut manifest = String::from("fx_version 'cerulean'\ngame 'gta5'\n");
    for (name, _) in scripts {
        manifest.push_str(&format!("client_script '{name}'\n"));
    }
    let mut files = BTreeMap::from_iter(scripts.iter().copied());
    files.insert("fxmanifest.lua", manifest.as_bytes());
    package(files)
}

fn package<K: AsRef<str>, V: AsRef<[u8]>>(files: BTreeMap<K, V>) -> Archive {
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
    files: BTreeMap<String, String>,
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
    fn new(name: &str, files: BTreeMap<String, String>, streams: Box<RawValue>) -> Self {
        Self {
            file_server: None,
            files,
            name: name.to_owned(),
            stream_files: Bytes::new(),
        }
        .with_streams(streams)
    }

    fn with_streams(&self, streams: Box<RawValue>) -> Self {
        let text: Box<str> = streams.into();
        Self {
            stream_files: custom::snapshot_bytes(Bytes::from(String::from(text))),
            ..self.clone()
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
    let resources = [CLIENT_RESOURCE]
        .into_iter()
        .filter(|name| requested.is_empty() || requested.contains(name))
        .filter_map(|name| {
            let (_, hash) = built_in_archive(name, onesync)?;
            let streams = RawValue::from_string("{}".into()).expect("empty stream map");
            let files = BTreeMap::from([(ARCHIVE_NAME.to_owned(), hash.clone())]);
            Some(Package::new(name, files, streams))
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
fn download(
    resource: &str,
    file: &str,
    onesync: bool,
    custom: &CustomResources,
) -> Option<custom::Content> {
    let (asset, _) = download_with_hash(resource, file, onesync, custom)?;
    asset.open_blocking(file).ok()
}

pub(super) fn download_with_hash<'a>(
    resource: &str,
    file: &str,
    onesync: bool,
    custom: &'a CustomResources,
) -> Option<(Asset, Option<&'a str>)> {
    if let Some(content) = custom.download_with_hash(resource, file) {
        return Some(content);
    }
    if file != ARCHIVE_NAME {
        return None;
    }
    let (bytes, hash) = built_in_archive(resource, onesync)?;
    Some((Asset::Memory(bytes.clone()), Some(hash)))
}

fn built_in_archive(resource: &str, onesync: bool) -> Option<&'static Archive> {
    match resource {
        CLIENT_RESOURCE if onesync => Some(&CLIENT_ARCHIVE),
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
            BTreeMap::from([(ARCHIVE_NAME.to_owned(), "abc".to_owned())]),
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
            BTreeMap::from([(ARCHIVE_NAME.to_owned(), "abc".to_owned())]),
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

    fn client_script(natives: &str) -> mlua::Result<mlua::Lua> {
        let lua = mlua::Lua::new();
        lua.load(
            r#"
source, now = 65535, 0
events, sent, threads, weapon = {}, {}, {}, 0
function RegisterNetEvent(name, fn) assert(not events[name]) events[name] = fn end
function AddEventHandler(name, fn) events[name] = fn end
function TriggerServerEvent(...) sent[#sent+1] = table.concat({...}, ',') end
function GetCurrentResourceName() return 'rust_client' end
function CreateThread(fn) threads[#threads+1] = coroutine.create(fn) end
Wait = coroutine.yield
function GetGameTimer() return now end
function GetCurrentPedWeapon(ped, visible) assert(ped == 7 and visible) return weapon ~= 0, weapon end
function GetAmmoInClip(ped, held) assert(ped == 7 and held == weapon) return clip ~= nil, clip end
function step(thread)
    local ok, delay = coroutine.resume(thread)
    assert(ok, delay)
    return delay
end
function running()
    local count = 0
    for _, thread in ipairs(threads) do
        if coroutine.status(thread) ~= 'dead' then count = count + 1 end
    end
    return count
end
"#,
        )
        .exec()?;
        lua.load(natives).exec()?;
        lua.load(&include_bytes!("client_resources/client.lua")[..])
            .exec()?;
        lua.load(
            r#"
blip, fog, stop = events['rust_client:blip'], events['rust_client:fog'], events.onClientResourceStop
assert(#threads == 1 and step(threads[1]) == nil and running() == 0)
assert(#sent == 1 and sent[1] == 'rust_client:ready')
"#,
        )
        .exec()?;
        Ok(lua)
    }

    #[test]
    fn unseen_hits_hurt_only_a_player_who_can_be_hurt() -> mlua::Result<()> {
        client_script(
            r#"
dead, invincible, protected, log = false, false, false, {}
function PlayerPedId() return 7 end
function PlayerId() return 1 end
function IsEntityDead(ped) assert(ped == 7) return dead end
function GetPlayerInvincible(player) assert(player == 1) return invincible end
function GetEntityCanBeDamaged(ped) assert(ped == 7) return not protected end
function GetEntityProofs(ped) assert(ped == 7) return true, bulletproof or 0 end
function IsEntityAVehicle() return false end
function IsEntityAPed() return true end
function SetEntityHealth(ped, health) log[#log+1] = ('health %d %d'):format(ped, health) end
function ApplyDamageToPed(ped, damage, armour)
    log[#log+1] = ('damage %d %d %s'):format(ped, damage, armour)
end
"#,
        )?
        .load(
            r#"
local hit = events['rust_client:damage']
hit(34, false)
hit(457, true)
assert(table.concat(log, ',') == 'damage 7 34 true,health 7 0')
dead = true hit(457, true) dead = false
invincible = true hit(457, true) invincible = false
protected = true hit(34, false) protected = false
bulletproof = 1 hit(34, false) bulletproof = nil
source = 1 hit(457, true)
assert(#log == 2)
"#,
        )
        .exec()
    }

    #[test]
    fn unseen_hits_hurt_the_vehicles_and_peds_of_the_player() -> mlua::Result<()> {
        client_script(
            r#"
log, controlled, driver, tough = {}, true, 0, false
local function set(name) return function(entity, value) log[#log+1] = ('%s %d %.1f'):format(name, entity, value) end end
function PlayerPedId() return 7 end
function NetworkDoesEntityExistWithNetworkId(id) return id ~= 404 end
function NetworkGetEntityFromNetworkId(id) return id end
function NetworkHasControlOfEntity() return controlled end
function IsEntityDead() return false end
function GetEntityCanBeDamaged() return true end
function GetEntityProofs() return true, false end
function IsEntityAVehicle(entity) return entity == 70 end
function IsEntityAPed(entity) return entity ~= 70 end
function IsPedAPlayer(ped) return ped == 8 end
function GetPedConfigFlag(_, flag) return flag == 2 and tough end
function GetVehicleHandlingFloat() return 0.3 end
function GetPedInVehicleSeat() return driver end
function GetEntityBoneIndexByName() return 3 end
local mt = {}
local function point(x, y, z) return setmetatable({x = x, y = y, z = z}, mt) end
function mt.__sub(a, b) return point(a.x - b.x, a.y - b.y, a.z - b.z) end
function mt.__len(a) return math.sqrt(a.x * a.x + a.y * a.y + a.z * a.z) end
function GetWorldPositionOfEntityBone() return point(0.0, 1.5, 0.0) end
function GetOffsetFromEntityInWorldCoords(_, x, y, z) return point(x, y, z) end
function GetVehicleBodyHealth() return 1000.0 end
function GetVehicleEngineHealth() return 900.0 end
function GetEntityHealth() return 800 end
function GetVehicleTyresCanBurst() return true end
SetVehicleBodyHealth, SetVehicleEngineHealth, SetVehicleTyreBurst = set('body'), set('engine'), set('tyre')
SetEntityHealth, ApplyDamageToPed = set('health'), set('damage')
"#,
        )?
        .load(
            r#"
local hit = events['rust_client:damage']
local function check(expected, ...)
    log = {}
    hit(...)
    assert(table.concat(log, ',') == expected, table.concat(log, ','))
end
check('body 70 970.0,health 70 770.0,engine 70 870.0', 100, false, {70, 0, {0.0, 1.0, 0.0}})
check('body 70 970.0,health 70 770.0,tyre 70 4.0', 100, false, {70, 3, {0.0, -1.0, 0.0}})
driver = 9
check('body 70 970.0,health 70 770.0', 100, false, {70, 9, {0.0, -1.0, 0.0}})
driver = 8
check('body 70 985.0,health 70 785.0', 100, false, {70, 0, {0.0, -1.0, 0.0}})
check('damage 90 26.0', 26, false, {90, 0, {0.0, 0.0, 0.0}})
check('health 90 0.0', 26, true, {90, 0, {0.0, 0.0, 0.0}})
tough = true
check('damage 90 26.0', 26, true, {90, 0, {0.0, 0.0, 0.0}})
check('', 26, true, {404, 0, {0.0, 0.0, 0.0}})
controlled = false
check('', 26, true, {90, 0, {0.0, 0.0, 0.0}})
"#,
        )
        .exec()
    }

    #[test]
    fn fog_appearance_only_resets_new_visible_remote_peds() -> mlua::Result<()> {
        client_script(
            r#"
now, remote, alpha, scans = 10, 0, 9, 0
function PlayerId() return 1 end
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
function PlayerPedId() return 7 end
function GetVehiclePedIsIn() return 20 end
function NetworkGetEntityIsNetworked() return false end
"#,
        )?
        .load(
            r#"
fog(true)
local function scan() return step(threads[2]) end
assert(scan()==50 and #threads==2)
remote, now = 22, 60
assert(scan()==0 and alpha==255)
alpha, hidden = 80, true
assert(scan()==0 and alpha==80)
hidden, fading = false, true
assert(scan()==0 and alpha==80)
fading, playerFade = false, true
assert(scan()==0 and alpha==80)
alpha, playerFade = 0, false
assert(scan()==0 and alpha==0)
alpha, now = 55, 560
assert(scan()==50 and alpha==55)
remote, now = 0, 610
assert(scan()==50 and alpha==55)
remote, now = 22, 660
assert(scan()==0 and alpha==255)
remote, now = 0, 710
assert(scan()==50)
joining, now = true, 760
assert(scan()==0)
local before = scans
for time = 761, 810 do
    now = time
    assert(scan()==0 and scans==before)
end
alpha, joining = 75, false
remote, now = 33, 820
assert(scan()==0 and alpha==255)
alpha, now = 65, 1300
assert(scan()==0 and alpha==255)
alpha, now = 65, 1320
assert(scan()==50 and alpha==65)
fog(false)
fog(true)
alpha = 75
assert(scan()==nil and alpha==75)
assert(step(threads[3])==0 and alpha==255)
fog(false)
alpha = 55
assert(step(threads[3])==nil and alpha==55)
"#,
        )
        .exec()
    }

    #[test]
    fn fog_camera_tracks_rendered_offsets_only_while_enabled() -> mlua::Result<()> {
        client_script(
            r#"
car, height = 0, 13
local mt = {}
function point(x,y,z) return setmetatable({x=x,y=y,z=z},mt) end
function mt.__sub(a,b) return point(a.x-b.x,a.y-b.y,a.z-b.z) end
function mt.__len(a) return math.sqrt(a.x*a.x+a.y*a.y+a.z*a.z) end
function PlayerPedId() return 7 end
function GetVehiclePedIsIn(ped,last) assert(ped==7 and not last) return car end
function NetworkGetEntityIsNetworked(entity) return entity==10 end
function NetworkGetNetworkIdFromEntity(entity) assert(entity==10) return 55 end
function GetEntityCoords(id) return point(id,0,10) end
function GetFinalRenderedCamCoord() return point(8,2,height) end
function PlayerId() return 1 end
function GetNumberOfPlayers() return 1 end
function GetActivePlayers() return {1} end
"#,
        )?
        .load(
            r#"
source = 0
fog(true)
source = 65535
fog(false)
fog('true')
assert(#threads==1)
fog(true)
source = 0
fog(false)
source = 65535
assert(#threads==2 and running()==1)
local function tick() return step(threads[2]) end
assert(tick()==50 and sent[2]=='rust_client:camera,-1,1,2,3')
now, height = 50, 13.05
assert(tick()==50 and #sent==2)
now, height = 100, 13.24
assert(tick()==50 and #sent==3)
now, height = 149, 14
assert(tick()==50 and #sent==3)
now = 150
assert(tick()==50 and #sent==4)
now = 399
assert(tick()==50 and #sent==4)
now = 449
assert(tick()==50 and #sent==5)
car, now = 10, 499
assert(tick()==50 and sent[6]=='rust_client:camera,55,-2,2,4')
car, now = 20, 549
assert(tick()==50 and #sent==6)
car, now = 10, 599
fog(true)
assert(#threads==2 and tick()==50 and #sent==7)
fog(false)
assert(tick()==nil and #sent==7)
fog(true)
fog(false)
fog(true)
fog(true)
assert(#threads==4 and step(threads[3])==nil)
assert(#sent==7 and step(threads[4])==50 and #sent==8)
"#,
        )
        .exec()
    }

    #[test]
    fn shots_are_reported_when_the_clip_of_the_same_weapon_shrinks() -> mlua::Result<()> {
        client_script(
            r#"
function PlayerId() return 1 end
function GetNumberOfPlayers() return 1 end
function GetActivePlayers() return {1} end
function PlayerPedId() return 7 end
function GetVehiclePedIsIn() return 20 end
function NetworkGetEntityIsNetworked() return false end
"#,
        )?
        .load(
            r#"
now = 1000
fog(true)
local function shots(time, held, left)
    now, weapon, clip = time, held, left
    assert(step(threads[2]) == 50)
    local count = 0
    for _, name in ipairs(sent) do
        if name == 'rust_client:shot' then count = count + 1 end
    end
    return count
end
assert(shots(1000, 5, 30) == 0)
assert(shots(1050, 5, 30) == 0)
assert(shots(1100, 5, 29) == 1)
assert(shots(1150, 5, 28) == 1)
assert(shots(1299, 5, 27) == 1)
assert(shots(1350, 5, 26) == 2)
assert(shots(1600, 5, 30) == 2)
assert(shots(1900, 6, 12) == 2)
assert(shots(2200, 0, nil) == 2)
assert(shots(2500, 6, 11) == 2)
assert(shots(2800, 6, 10) == 3)
"#,
        )
        .exec()
    }

    #[test]
    fn repeated_fog_toggles_leave_one_thread() -> mlua::Result<()> {
        client_script(
            r#"
function PlayerId() return 1 end
function GetNumberOfPlayers() return 1 end
function GetActivePlayers() return {1} end
function PlayerPedId() return 7 end
function GetVehiclePedIsIn() return 20 end
function NetworkGetEntityIsNetworked() return false end
"#,
        )?
        .load(
            r#"
local function advance()
    for _, thread in ipairs(threads) do
        if coroutine.status(thread) ~= 'dead' then step(thread) end
    end
    return running()
end
assert(advance()==0)
fog(true)
assert(advance()==1)
for _ = 1, 5 do
    fog(false)
    fog(true)
    fog(true)
end
assert(advance()==1)
fog(false)
assert(advance()==0)
fog(true)
assert(advance()==1)
fog(false)
assert(advance()==0)
"#,
        )
        .exec()
    }

    const BLIP_NATIVES: &str = r#"
serial, active, entities, checks = 0, {}, {}, 0
local function add(kind)
    return function(...)
        serial = serial + 1
        active[serial] = kind .. ':' .. table.concat({...}, ',')
        return serial
    end
end
AddBlipForCoord, AddBlipForArea = add('coord'), add('area')
AddBlipForRadius, AddBlipForEntity = add('radius'), add('entity')
function DoesBlipExist(id) checks = checks + 1 return active[id] ~= nil end
function RemoveBlip(id) assert(active[id]) active[id] = nil end
function SetBlipSprite(id, sprite) assert(active[id]) active[id] = sprite end
function NetworkDoesEntityExistWithNetworkId(id) checks = checks + 1 return entities[id] ~= nil end
function NetworkGetEntityFromNetworkId(id) return entities[id] end
function DoesEntityExist(entity) return entity ~= 0 end
"#;

    #[test]
    fn blip_client_keeps_coincident_markers_separate_across_replays() -> mlua::Result<()> {
        client_script(BLIP_NATIVES)?
            .load(
                r#"
local point = {10,20,30}
blip(3,'coord',point)
blip(4,'coord',point)
blip(4,'coord',point)
assert(active[1]=='coord:10,20,30' and active[2]==active[1] and not active[3])
blip(4,'sprite',280)
assert(active[2]==280)
source = 0
blip(4,'remove')
blip(6,'coord',point)
assert(active[2] and not active[3])
source = 65535
blip(3,'remove')
blip(3,'remove')
assert(not active[1] and active[2])
blip(4,'remove')
assert(next(active) == nil)
blip(5,'radius',{1,2,3,4})
blip(6,'area',{1,2,3,4,5})
blip(7,'unknown',point)
assert(active[3]=='radius:1,2,3,4' and active[4]=='area:1,2,3,4,5' and serial==4)
stop('other')
assert(active[3] and active[4])
stop('rust_client')
assert(next(active) == nil and #threads == 1)
"#,
            )
            .exec()
    }

    #[test]
    fn blip_client_polls_only_while_entity_blips_exist() -> mlua::Result<()> {
        client_script(BLIP_NATIVES)?
            .load(
                r#"
blip(1,'coord',{1,2,3})
blip(1,'sprite',5)
assert(#threads==1)
blip(2,'entity',40)
blip(2,'sprite',8)
blip(3,'entity',41)
assert(#threads==2 and serial==1)
local poll = threads[2]
assert(step(poll)==500 and step(poll)==500 and serial==1)
entities[40] = 90
assert(step(poll)==500 and active[2]==8 and serial==2)
active[2] = nil
assert(step(poll)==500 and active[3]==8)
blip(2,'remove')
assert(step(poll)==500 and not active[3])
entities[41] = 91
blip(3,'remove')
local before = checks
assert(step(poll)==nil and running()==0 and checks==before and serial==3)
blip(3,'entity',41)
blip(3,'entity',41)
assert(#threads==3 and active[4]=='entity:91')
assert(step(threads[3])==500 and step(threads[3])==500 and serial==4)
stop('rust_client')
assert(next(active)==nil)
"#,
            )
            .exec()
    }

    #[tokio::test]
    async fn client_package_is_sent_only_with_onesync() {
        let mappings = crate::config::FileServers::default();
        let custom = CustomResources::default();
        let document = configuration("", None, true, &custom, &mappings);
        let packages = document["resources"].as_array().unwrap();
        let archive = download(CLIENT_RESOURCE, ARCHIVE_NAME, true, &custom)
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0]["name"], CLIENT_RESOURCE);
        assert_eq!(packages[0]["files"][ARCHIVE_NAME], sha1_hex(&archive));
        assert_archive(
            &archive,
            &[
                ("client.lua", include_bytes!("client_resources/client.lua")),
                (
                    "fxmanifest.lua",
                    b"fx_version 'cerulean'\ngame 'gta5'\nclient_script 'client.lua'\n",
                ),
            ],
        );
        assert_eq!(
            configuration("", None, false, &custom, &mappings)["resources"],
            json!([])
        );
        assert!(download(CLIENT_RESOURCE, ARCHIVE_NAME, false, &custom).is_none());
        for name in ["rust_spawn", "rust_blips", "rust_fog"] {
            let response = configuration("", Some(name), true, &custom, &mappings);
            assert_eq!(response["resources"], json!([]));
            assert!(download(name, ARCHIVE_NAME, true, &custom).is_none());
        }
    }

    #[tokio::test]
    async fn configuration_hash_matches_the_archive_and_filters_use_stock_empty_segments() {
        let file_server = "http://127.0.0.1:30120/files";
        let custom = CustomResources::default();
        let mappings = crate::config::FileServers::default();
        let response = configuration(file_server, None, true, &custom, &mappings);
        let archive = download(CLIENT_RESOURCE, ARCHIVE_NAME, true, &custom)
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(response["fileServer"], file_server);
        assert_eq!(response["resources"][0]["name"], CLIENT_RESOURCE);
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
            configuration(file_server, Some(""), true, &custom, &mappings),
            response
        );
        assert_eq!(
            configuration(file_server, Some(";other"), true, &custom, &mappings),
            response
        );
        assert_eq!(
            configuration(
                file_server,
                Some("other;rust_client"),
                true,
                &custom,
                &mappings,
            )["resources"],
            json!([response["resources"][0]])
        );
        assert_eq!(
            configuration(
                file_server,
                Some("other;;rust_client"),
                true,
                &custom,
                &mappings,
            )["resources"],
            json!([])
        );
        assert!(download("example", ARCHIVE_NAME, true, &custom).is_none());
        assert!(download(CLIENT_RESOURCE, "../resource.rpf", true, &custom).is_none());
        assert!(download(CLIENT_RESOURCE, "spawn.lua", true, &custom).is_none());
    }

    #[tokio::test]
    async fn built_in_archives_validate_if_range_with_their_advertised_hash() {
        use axum::http::{HeaderMap, StatusCode, header};

        {
            let custom = CustomResources::default();
            let archive = &*CLIENT_ARCHIVE;
            let tag = format!("\"{}\"", archive.1);
            for (condition, status) in [
                (tag.as_str(), StatusCode::PARTIAL_CONTENT),
                ("\"stale\"", StatusCode::OK),
            ] {
                let mut headers = HeaderMap::new();
                headers.insert(header::RANGE, "bytes=4-7".parse().unwrap());
                headers.insert(header::IF_RANGE, condition.parse().unwrap());
                let (content, hash) =
                    download_with_hash(CLIENT_RESOURCE, ARCHIVE_NAME, true, &custom).unwrap();
                let response = content
                    .open_blocking(ARCHIVE_NAME)
                    .unwrap()
                    .serve(&headers, hash);
                assert_eq!(response.status(), status);
                assert_eq!(response.headers()[header::ETAG], tag);
                let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                let expected = if status == StatusCode::OK {
                    &archive.0[..]
                } else {
                    &archive.0[4..8]
                };
                assert_eq!(body, expected);
            }
        }
    }

    fn assert_archive(archive: &[u8], files: &[(&str, &[u8])]) {
        let field = |offset| u32::from_le_bytes(archive[offset..offset + 4].try_into().unwrap());
        let count = files.len() as u32;
        assert_eq!(&archive[..4], b"RPF2");
        assert_eq!(field(4), 4096);
        assert_eq!(field(8), count + 1);
        assert_eq!(field(16), 0);
        assert_eq!(field(2048), 0);
        assert_eq!(field(2052), count);
        assert_eq!(field(2056), 0x8000_0001);
        assert_eq!(field(2060), count);
        let names = 2048 + 16 * (files.len() + 1);
        for (index, &(name, contents)) in files.iter().enumerate() {
            let entry = 2048 + 16 * (index + 1);
            let name_offset = names + field(entry) as usize;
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
