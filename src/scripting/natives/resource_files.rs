use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

use mlua::{Function, Lua, LuaString, Table, Value};

use crate::{
    resources::ResourceDefinition,
    scripting::{MAX_BUFFER_BYTES, ScriptResources},
};

use super::arguments::{c_string, scalar_argument, string_argument, string_getter};

mod vfs;

pub(super) const REGISTER_ASSET: i64 = 0x9862_b266;

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    resources: Rc<ScriptResources>,
) -> mlua::Result<Function> {
    let resource_exists = Rc::clone(&resources);
    let exists = lua.create_function(move |_, name: LuaString| {
        Ok(find_metadata(&resource_exists, &name).is_some())
    })?;
    let resource_metadata = Rc::clone(&resources);
    let metadata_count = lua.create_function(move |_, (name, key): (LuaString, LuaString)| {
        let key = key.as_bytes();
        Ok(
            find_metadata(&resource_metadata, &name).map_or(0, |resource| {
                resource.metadata.entries(c_string(&key)).len()
            }),
        )
    })?;
    let resource_metadata = Rc::clone(&resources);
    let metadata_value = lua.create_function(
        move |lua, (name, key, index): (LuaString, LuaString, i32)| {
            let key = key.as_bytes();
            usize::try_from(index)
                .ok()
                .and_then(|index| {
                    let resource = find_metadata(&resource_metadata, &name)?;
                    resource
                        .metadata
                        .entries(c_string(&key))
                        .get(index)
                        .map(|value| lua.create_string(c_string(value)))
                })
                .transpose()
        },
    )?;
    let resource_paths = Rc::clone(&resources);
    let get_path = lua.create_function(move |lua, name: LuaString| {
        find_metadata(&resource_paths, &name)
            .map(|resource| lua.create_string(&resource.display_path))
            .transpose()
    })?;
    let resource_paths = Rc::clone(&resources);
    let load_file = lua.create_function(move |lua, (name, path): (LuaString, LuaString)| {
        let bytes = path.as_bytes();
        let data = find_resource(&resource_paths, &name)
            .zip(std::str::from_utf8(c_string(&bytes)).ok())
            .and_then(|((_, resource), path)| {
                crate::watchdog::work("LoadResourceFile", || read_file(&resource.root, path))
            });
        data.map(|data| lua.create_string(data)).transpose()
    })?;
    let asset_resources = Rc::clone(&resources);
    let register_asset = lua.create_function(
        move |_, (name, path): (Option<LuaString>, Option<LuaString>)| {
            let Some(name) = name else {
                return Ok((None, Some("Argument at index 0 was null.")));
            };
            let Some((name, resource)) = find_resource(&asset_resources, &name) else {
                return Ok((
                    None,
                    Some("Invalid resource name passed to REGISTER_RESOURCE_ASSET."),
                ));
            };
            let Some(path) = path else {
                return Ok((None, Some("Argument at index 1 was null.")));
            };
            let bytes = path.as_bytes();
            let cache = str::from_utf8(c_string(&bytes))
                .ok()
                .and_then(|path| resource_path(&resource.root, path))
                .and_then(|path| {
                    asset_resources
                        .client_packages
                        .borrow_mut()
                        .register_asset(&name, &resource.root, &path)
                        .ok()
                });
            Ok(match cache {
                Some(cache) => (Some(cache.to_string()), None),
                None => (
                    None,
                    Some("Failed to register streaming file in REGISTER_RESOURCE_ASSET."),
                ),
            })
        },
    )?;
    let asset_bindings = crate::scripting::builtin::load!(
        lua,
        "Resource asset registration",
        r#"
local register_asset, str = ...
local fail = error

local function raw(name, path)
    local cache, message = register_asset(name, path)
    if message then fail("native 000000009862b266: " .. message, 0) end
    return cache
end

local function named(name, path)
    return raw(str(name), str(path))
end

return named, raw
"#
    )?
    .call::<(Function, Function)>((register_asset, string_argument(lua)?))?;
    globals.raw_set("RegisterResourceAsset", asset_bindings.0)?;
    vfs::register(lua, resource, Rc::clone(&resources))?;
    let caller = resource.to_owned();
    let save_file = lua.create_function(
        move |_, (name, path, data, length): (LuaString, LuaString, Option<LuaString>, i32)| {
            let Some((target, resource)) = find_resource(&resources, &name) else {
                return Ok(Value::Boolean(false));
            };
            if !resources.write_granted(&caller, &target) {
                return Ok(Value::Boolean(false));
            }
            let bytes = path.as_bytes();
            let output = std::str::from_utf8(c_string(&bytes))
                .ok()
                .and_then(|path| save_target(&resource.root, path));
            let Some((output, create, existing)) = output else {
                return Ok(Value::Boolean(false));
            };
            if resources.open_writers.borrow().contains(&output) {
                return Ok(Value::Boolean(false));
            }
            let Some(data) = data else {
                return Ok(Value::Nil);
            };
            let bytes = data.as_bytes();
            let selected = match length {
                -1 | 0 => Some(c_string(&bytes)),
                length => usize::try_from(length)
                    .ok()
                    .and_then(|length| bytes.get(..length)),
            };
            let saved = selected.is_some_and(|bytes| {
                crate::contained_file::changed();
                let mut options = OpenOptions::new();
                options.write(true);
                if create {
                    options.create_new(true);
                } else {
                    options.truncate(true);
                }
                crate::watchdog::work("SaveResourceFile", || {
                    existing
                        .map_or_else(
                            || options.open(&output),
                            |file| file.set_len(0).map(|()| file),
                        )
                        .and_then(|mut file| file.write_all(bytes))
                        .is_ok()
                })
            });
            Ok(if saved {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        },
    )?;

    let bindings = crate::scripting::builtin::load!(lua, "Resource metadata and file natives", r#"
local exists, count, metadata, get_path, load_file, save_file, str, metadata_index, data_length, strings = ...
local fail = error

local function check(value, hash, index)
    if value == nil then
        fail("native " .. hash .. ": Argument at index " .. index .. " was null.", 0)
    end
end

return {
    GetNumResourceMetadata = strings(function(name, key)
        name, key = str(name), str(key)
        check(name, "000000000776e864", 0)
        if key == nil and not exists(name) then return 0 end
        check(key, "000000000776e864", 1)
        return count(name, key)
    end, count, 2),
    GetResourceMetadata = strings(function(name, key, index)
        name, key, index = str(name), str(key), metadata_index(index)
        check(name, "00000000964bab1d", 0)
        if key == nil and not exists(name) then return nil end
        check(key, "00000000964bab1d", 1)
        return metadata(name, key, index)
    end, metadata, 3),
    GetResourcePath = strings(function(name)
        name = str(name)
        check(name, "0000000061dcf017", 0)
        return get_path(name)
    end, get_path, 1),
    LoadResourceFile = strings(function(name, path)
        name, path = str(name), str(path)
        check(path, "0000000076a9ee1f", 1)
        check(name, "0000000076a9ee1f", 0)
        return load_file(name, path)
    end, load_file, 2),
    SaveResourceFile = function(name, path, data, length)
        name, path, data, length = str(name), str(path), str(data), data_length(length)
        check(name, "00000000a09e7e7b", 0)
        if path == nil and not exists(name) then return false end
        check(path, "00000000a09e7e7b", 1)
        local result = save_file(name, path, data, length)
        check(result, "00000000a09e7e7b", 2)
        return result
    end
}
"#)?
        .call::<Table>((
            exists,
            metadata_count,
            metadata_value,
            get_path,
            load_file,
            save_file,
            string_argument(lua)?,
            scalar_argument(lua, 0x964b_ab1d)?,
            scalar_argument(lua, 0xa09e_7e7b)?,
            string_getter(lua)?,
        ))?;
    for entry in bindings.pairs::<LuaString, Function>() {
        let (name, function) = entry?;
        globals.raw_set(name, function)?;
    }
    Ok(asset_bindings.1)
}

fn find_metadata(resources: &ScriptResources, name: &LuaString) -> Option<Rc<ResourceDefinition>> {
    let bytes = name.as_bytes();
    let name = std::str::from_utf8(c_string(&bytes)).ok()?;
    let registry = resources.registry.borrow();
    registry
        .resolve(name)
        .map(|(_, resource)| Rc::clone(&resource.definition))
        .or_else(|| registry.retired_providers.get(name).cloned())
}

fn find_resource(
    resources: &ScriptResources,
    name: &LuaString,
) -> Option<(Rc<str>, Rc<ResourceDefinition>)> {
    let bytes = name.as_bytes();
    let name = std::str::from_utf8(c_string(&bytes)).ok()?;
    resources
        .find(name)
        .filter(|(_, resource)| {
            matches!(
                crate::scripting::protected_resource(&resource.definition),
                Ok(false)
            )
        })
        .map(|(name, resource)| (name, Rc::clone(&resource.definition)))
}

fn resource_path(root: &Path, requested: &str) -> Option<PathBuf> {
    let requested = requested.trim_start_matches(['/', '\\']);
    if requested.is_empty() || requested.contains(':') {
        return None;
    }

    let requested = if cfg!(windows) || !requested.contains('\\') {
        Cow::Borrowed(requested)
    } else {
        Cow::Owned(requested.replace('\\', "/"))
    };
    let relative = Path::new(requested.as_ref());
    if relative.components().any(|part| {
        part.as_os_str()
            .to_str()
            .is_some_and(|s| s.trim_end_matches([' ', '.']).eq_ignore_ascii_case(".fxap"))
    }) {
        return None;
    }
    relative.is_relative().then(|| root.join(relative))
}

pub(in crate::scripting) fn read_file(root: &Path, requested: &str) -> Option<Vec<u8>> {
    let (file, _, size) = open_contained(root, &resource_path(root, requested)?)?;
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(MAX_BUFFER_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_BUFFER_BYTES).then_some(bytes)
}

#[cfg_attr(windows, inline(never))]
fn open_contained(root: &Path, path: &Path) -> Option<(File, PathBuf, u64)> {
    let (file, resolved) =
        crate::contained_file::open_resolved(OpenOptions::new().read(true), path).ok()?;
    if !resolved.starts_with(root) {
        return None;
    }
    let metadata = file.metadata().ok()?;
    (metadata.is_file() && metadata.len() <= MAX_BUFFER_BYTES as u64).then_some((
        file,
        resolved,
        metadata.len(),
    ))
}

fn save_target(root: &Path, requested: &str) -> Option<(PathBuf, bool, Option<File>)> {
    let path = resource_path(root, requested)?;
    let opened = crate::contained_file::open_resolved(OpenOptions::new().write(true), &path);
    let Ok((file, resolved)) = opened else {
        return writable_file(root, requested).map(|(path, create)| (path, create, None));
    };
    let contained = resolved.starts_with(root) && file.metadata().ok()?.is_file();
    contained.then_some((resolved, false, Some(file)))
}

fn writable_file(root: &Path, requested: &str) -> Option<(PathBuf, bool)> {
    let path = resource_path(root, requested)?;
    match fs::symlink_metadata(&path) {
        Ok(_) => {
            let path = path.canonicalize().ok()?;
            (path.starts_with(root) && path.is_file()).then_some((path, false))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent()?.canonicalize().ok()?;
            let filename = path.file_name()?;
            parent
                .starts_with(root)
                .then(|| (parent.join(filename), true))
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    #[test]
    fn reads_current_binary_contents_after_resize() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("asset.bin");
        for bytes in [vec![0xff; 1 << 20], vec![0, 0x80, 0], Vec::new()] {
            std::fs::write(&path, &bytes)?;
            assert_eq!(read_file(&root, "asset.bin"), Some(bytes));
        }
        Ok(())
    }

    #[test]
    fn links_that_leave_the_resource_are_neither_read_nor_written() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let root = base.join("resource");
        let outside = base.join("outside");
        fs::create_dir(&root)?;
        fs::create_dir(&outside)?;
        fs::write(outside.join("secret.txt"), "secret")?;
        let link = root.join("linked");
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &outside])
            .output()?
            .status
            .success();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, &link).is_ok();
        assert!(linked);
        for name in ["linked/secret.txt", "linked/new.txt"] {
            assert_eq!(read_file(&root, name), None);
            assert!(save_target(&root, name).is_none());
        }
        assert_eq!(fs::read(outside.join("secret.txt"))?, b"secret");
        #[cfg(windows)]
        fs::remove_dir(&link)?;
        Ok(())
    }

    #[test]
    fn reads_manifest_metadata_and_enforces_file_permissions_at_resource_startup() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let resources = directory.path();
        for name in ["probe", "peer", "readonly"] {
            fs::create_dir(resources.join(name))?;
        }
        fs::write(
            resources.join("probe/fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nprovide 'probe_alias'\ntags {'one', 'two'}\ntag 'three' { text = 'value' }\nserver_script 'server.lua'",
        )?;
        fs::write(resources.join("probe/seed.bin"), b"A\0B\xff\n")?;
        fs::create_dir(resources.join("probe/folder"))?;
        File::create(resources.join("probe/oversize.bin"))?.set_len(MAX_BUFFER_BYTES as u64 + 1)?;
        fs::write(
            resources.join("peer/fxmanifest.lua"),
            "description 'Peer'\nprovide 'peer_alias'",
        )?;
        fs::write(
            resources.join("readonly/fxmanifest.lua"),
            "description 'Read only'\nprovide 'readonly_alias'",
        )?;
        fs::write(resources.join("readonly/seed.txt"), "readable")?;
        fs::write(
            resources.join("probe/server.lua"),
            r#"
local current = GetCurrentResourceName()
assert(GetNumResourceMetadata(current, "tag") == 3)
assert(GetNumResourceMetadata(current, "TAG") == 0)
assert(GetNumResourceMetadata("unknown", nil) == 0)
assert(GetResourceMetadata(current, "tag", 0) == "one")
assert(GetResourceMetadata(current, "tag", 0x100000001) == "two")
assert(GetResourceMetadata(current, "tag", {__data = 2}) == "three")
assert(select('#', GetResourceMetadata(current, "tag", 3, "extra")) == 1)
local strings = getmetatable("")
strings.__tostring = function(value)
    if value == current then return "unknown" end
    return value
end
local redirected = GetResourceState(current)
local missing = GetResourceMetadata(current, "tag", 0)
strings.__tostring = nil
assert(redirected == "missing" and missing == nil)
assert(GetResourceState(current) == "starting")
assert(GetResourceMetadata("probe_alias", "tag", 2) == "three")
assert(GetResourceMetadata(current, "tag", -1) == nil)
assert(GetResourceMetadata(current, "tag", 3) == nil)
assert(GetResourceMetadata(current, "tag_extra", 0) == '{"text":"value"}')
assert(GetResourceMetadata("peer", "description", 0) == "Peer")
assert(GetResourcePath(current):match("/probe$"))
assert(GetResourcePath("unknown") == nil)

assert(LoadResourceFile(current, "/seed.bin") == "A\0B\255\n")
assert(LoadResourceFile(current, "absent.bin") == nil)
assert(LoadResourceFile(current, "folder") == nil)
assert(LoadResourceFile(current, "../readonly/seed.txt") == nil)
assert(LoadResourceFile(current, "oversize.bin") == nil)
assert(LoadResourceFile("readonly", "seed.txt") == "readable")
assert(SaveResourceFile(current, "payload.bin", "x\0y", 3) == 1)
assert(LoadResourceFile(current, "payload.bin") == "x\0y")
assert(SaveResourceFile(current, "payload.bin", "p\0q", -1) == 1)
assert(LoadResourceFile(current, "payload.bin") == "p")
assert(SaveResourceFile(current, "payload.bin", "", 0) == 1)
assert(LoadResourceFile(current, "payload.bin") == "")
assert(SaveResourceFile(current, "invalid.bin", "data", 9) == false)
assert(SaveResourceFile(current, "nonexistent/data.bin", "data", -1) == false)
assert(SaveResourceFile("unknown", "data.bin", "data", -1) == false)
assert(SaveResourceFile("readonly", "denied.bin", "data", -1) == false)
assert(SaveResourceFile("readonly_alias", "denied.bin", "data", -1) == false)
assert(SaveResourceFile(current, "../readonly/denied.bin", "data", -1) == false)
assert(SaveResourceFile("peer", "granted.bin", "data", -1) == 1)
assert(SaveResourceFile("peer_alias", "granted.bin", "x\0y", 3) == 1)
assert(LoadResourceFile("peer", "granted.bin") == "x\0y")
assert(not io.open('@probe/../readonly/seed.txt'))
assert(not io.open('@probe/folder/../../readonly/seed.txt', 'w'))
assert(not io.open('@probe/oversize.bin'))
assert(not io.open('@probe/.fxap', 'w'))
assert(not io.open('@probe/seed.bin:other', 'w'))
assert(not io.open('@readonly/denied.bin', 'w'))
assert(not io.open('@peer_alias/denied.bin', 'w'))
assert(not io.open('../server.cfg', 'wb'))
assert(not io.popen('ls "' .. GetResourcePath('readonly') .. '/"'))
local granted = assert(io.open('@peer/io.bin', 'wb'))
assert(granted:write('a\0b') and granted:close())
assert(LoadResourceFile('peer', 'io.bin') == 'a\0b')
local limited = assert(io.open('@probe/limit.bin', 'w'))
assert(limited:seek('set', 16777216) and not limited:write('x'))
assert(limited:close() and LoadResourceFile('probe', 'limit.bin') == '')
local handles = {}
for i = 1, 128 do handles[i] = assert(io.open('@probe/seed.bin')) end
local denied, _, code = io.open('@probe/overflow.bin', 'w')
assert(denied == nil and code == 24)
for _,h in ipairs(handles) do assert(h:close()) end
assert(io.open('@probe/seed.bin'):close())

local function refused(...)
    local ok, message, code = ...
    assert(ok == nil and message:find('Permission denied') and code == 13)
end
SaveResourceFile(current, "old.txt", "x", -1)
refused(os.rename('@probe/old.txt', '@readonly/old.txt'))
refused(os.rename('@probe/old.txt', '@probe/seed.bin'))
refused(os.rename('@readonly/seed.txt', '@probe/stolen.txt'))
refused(os.remove('@readonly/seed.txt'))
refused(os.remove('@probe/../readonly/seed.txt'))
refused(os.remove('../server.cfg'))
refused(os.remove('@probe/folder'))
local open = assert(io.open('@probe/old.txt', 'w'))
refused(os.remove('@probe/old.txt'))
open:close()
assert(os.rename(GetResourcePath(current) .. '/old.txt', '@peer/new.txt') == true)
assert(os.remove('@peer/new.txt') == true and LoadResourceFile('peer', 'new.txt') == nil)
assert(os.createdir('@probe/made') == true)
assert(select(2, os.createdir('@probe/made')):find('Directory already exists'))
assert(select(2, os.createdir('@readonly/made')):find('Failed to create directory'))
assert(os.time() > 0 and os.tmpname() == 'tmp_1')
file_tests_done = true
"#,
        )?;

        let mut config = ServerConfig::default();
        config.start_resources.push("probe".into());
        config
            .resource_write_permissions
            .insert("probe".into(), vec!["peer".into()]);
        let catalog = ResourceCatalog::discover(resources)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let globals = runtime.lifecycle.resources.borrow()[0].test_lua().globals();
        assert!(globals.get::<bool>("file_tests_done")?);
        assert_eq!(fs::read(resources.join("probe/payload.bin"))?, b"");
        assert_eq!(fs::read(resources.join("peer/granted.bin"))?, b"x\0y");
        assert!(!resources.join("readonly/denied.bin").exists());
        assert!(resources.join("readonly/seed.txt").exists());
        assert!(!resources.join("readonly/made").exists());
        assert!(!resources.join("probe/invalid.bin").exists());
        assert!(!resources.join("probe/overflow.bin").exists());
        assert_eq!(fs::read(resources.join("peer/io.bin"))?, b"a\0b");
        Ok(())
    }
}
