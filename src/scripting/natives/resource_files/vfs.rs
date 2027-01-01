use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use mlua::{
    AnyUserData, Error, Lua, LuaString, MetaMethod, Result, Table, UserData, UserDataMethods,
    UserDataRef, Value,
};

use super::{open_contained, resource_path, writable_file};
use crate::scripting::{
    MAX_BUFFER_BYTES, MAX_SOURCE_BYTES, ResourceStatus, ScriptResource, ScriptResources, builtin,
};

struct Handle<const DIRECTORY: bool>;

impl<const DIRECTORY: bool> UserData for Handle<DIRECTORY> {
    fn add_fields<F: mlua::UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(
            MetaMethod::Type,
            if DIRECTORY { "DIRECTORY*" } else { "FILE*" },
        );
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function(
            MetaMethod::Index,
            |_, (handle, key): (AnyUserData, Value)| {
                handle.user_value::<Table>()?.get::<Value>(key)
            },
        );
        methods.add_meta_function(MetaMethod::ToString, |_, handle: AnyUserData| {
            handle
                .nth_user_value::<mlua::Function>(2)?
                .call::<LuaString>(handle)
        });
    }
}

struct MountedFile {
    name: Rc<str>,
    status: Weak<ResourceStatus>,
    path: PathBuf,
    writer: Option<Weak<ScriptResources>>,
}

impl Drop for MountedFile {
    fn drop(&mut self) {
        if let Some(resources) = self.writer.as_ref().and_then(Weak::upgrade) {
            resources.open_writers.borrow_mut().remove(&self.path);
        }
    }
}

impl UserData for MountedFile {}

impl MountedFile {
    fn open(&self, resources: &ScriptResources, options: &OpenOptions) -> Option<File> {
        let registry = resources.registry.borrow();
        let entry = registry.entries.get(&self.name)?;
        if !self.status.ptr_eq(&Rc::downgrade(&entry.status)) {
            return None;
        }
        let (file, path) = crate::contained_file::open_resolved(options, &self.path).ok()?;
        (path == self.path
            && path.starts_with(&entry.definition.root)
            && file.metadata().ok()?.is_file())
        .then_some(file)
    }

    fn open_read(&self, resources: &ScriptResources) -> Option<File> {
        let file = self.open(resources, OpenOptions::new().read(true))?;
        if file.metadata().ok()?.len() > MAX_BUFFER_BYTES as u64 {
            return None;
        }
        #[cfg(test)]
        tests::record_open();
        Some(file)
    }

    fn write(
        &self,
        resources: &ScriptResources,
        position: Option<u32>,
        bytes: &[u8],
    ) -> Option<u64> {
        self.writer.as_ref()?;
        crate::contained_file::changed();
        let mut file = self.open(resources, OpenOptions::new().write(true))?;
        let size = file.metadata().ok()?.len();
        let offset = position.map(u64::from).unwrap_or(size);
        let end = offset.checked_add(bytes.len() as u64)?;
        if size.max(end) > MAX_BUFFER_BYTES as u64 {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.write_all(bytes).ok()?;
        file.set_len(end).ok()?;
        Some(end)
    }
}

struct Mount {
    name: Rc<str>,
    entry: Rc<ScriptResource>,
    relative: String,
}

fn resolve(resources: &ScriptResources, input: &str, directory: bool) -> Option<Mount> {
    if input.len() > 4096 || input.contains(['\0', '"']) {
        return None;
    }
    let registry = resources.registry.borrow();
    let normalized = input.replace('\\', "/").replace("//", "/");
    let (name, entry, relative) = if let Some(mount) = normalized.strip_prefix('@') {
        let (name, relative) = mount.split_once('/').unwrap_or((mount, ""));
        if !directory && !input[1..].starts_with(&format!("{name}/")) {
            return None;
        }
        let (key, entry) = registry.entries.get_key_value(name)?;
        (key, entry, relative)
    } else {
        registry
            .entries
            .iter()
            .filter_map(|(name, entry)| {
                let suffix = strip_display_path(&normalized, &entry.definition.display_path)?;
                let relative = if suffix.is_empty() {
                    ""
                } else {
                    suffix.strip_prefix('/')?
                };
                Some((name, entry, relative))
            })
            .min_by_key(|(_, _, relative)| relative.len())?
    };
    if crate::scripting::protected_resource(&entry.definition).ok()?
        || relative.contains(':')
        || (!directory && relative.ends_with('/'))
    {
        return None;
    }
    let mut parts = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." if directory => {
                parts.pop()?;
            }
            ".." => return None,
            _ if part.eq_ignore_ascii_case(".fxap") => return None,
            _ => parts.push(part),
        }
    }
    Some(Mount {
        name: Rc::clone(name),
        entry: Rc::clone(entry),
        relative: parts.join("/"),
    })
}

fn strip_display_path<'a>(normalized: &'a str, display: &str) -> Option<&'a str> {
    let mut pieces = display.split("//");
    let first = normalized.strip_prefix(pieces.next()?)?;
    pieces.try_fold(first, |rest, piece| {
        rest.strip_prefix('/')?.strip_prefix(piece)
    })
}

fn directory_entries(root: &Path, relative: &str) -> Result<Option<Vec<String>>> {
    let Ok(path) = root.join(relative).canonicalize() else {
        return Ok(None);
    };
    if !path.starts_with(root) {
        return Ok(None);
    }
    let Ok(entries) = path.read_dir() else {
        return Ok(None);
    };
    let mut files = Vec::new();
    let mut bytes = 0;
    for entry in entries {
        let Ok(entry) = entry else { return Ok(None) };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(".fxap") {
            continue;
        }
        bytes += name.len();
        if files.len() == 4096 || bytes > MAX_SOURCE_BYTES as usize {
            return Err(Error::runtime("resource directory listing limit exceeded"));
        }
        files.push(name);
    }
    files.sort_by_cached_key(|name| name.to_lowercase());
    Ok(Some(files))
}

fn open_file(
    resources: &Rc<ScriptResources>,
    path: &str,
    write: bool,
    caller: &str,
) -> Option<MountedFile> {
    let mount = resolve(resources, path, false)?;
    let root = &mount.entry.definition.root;
    let writable = write && resources.write_granted(caller, &mount.name);
    let path = match open_contained(root, &resource_path(root, &mount.relative)?) {
        Some((_, path, _)) => path,
        None => {
            let (path, create) = writable_file(root, &mount.relative)?;
            if !create || !writable {
                return None;
            }
            crate::contained_file::changed();
            File::create_new(&path).ok()?;
            open_contained(root, &path)?.1
        }
    };
    if path.file_name()?.eq_ignore_ascii_case(".fxap") {
        return None;
    }
    #[cfg(test)]
    tests::record_open();
    if writable && !resources.open_writers.borrow_mut().insert(path.clone()) {
        return None;
    }
    Some(MountedFile {
        name: mount.name,
        status: Rc::downgrade(&mount.entry.status),
        path,
        writer: writable.then(|| Rc::downgrade(resources)),
    })
}

fn changeable(resources: &ScriptResources, input: &str, caller: &str) -> Option<(PathBuf, bool)> {
    let mount = resolve(resources, input, false)?;
    if !resources.write_granted(caller, &mount.name) {
        return None;
    }
    writable_file(&mount.entry.definition.root, &mount.relative)
}

fn removable(resources: &ScriptResources, input: &str, caller: &str) -> Option<PathBuf> {
    let (path, free) = changeable(resources, input, caller)?;
    (!free && !resources.open_writers.borrow().contains(&path)).then_some(path)
}

fn change_file(
    resources: &ScriptResources,
    operation: &str,
    from: &str,
    to: Option<&str>,
    caller: &str,
) -> Option<()> {
    crate::contained_file::changed();
    match (operation, to) {
        ("remove", None) => fs::remove_file(removable(resources, from, caller)?).ok(),
        ("rename", Some(to)) => {
            let from = removable(resources, from, caller)?;
            let (to, free) = changeable(resources, to, caller)?;
            if !free {
                return None;
            }
            fs::rename(from, to).ok()
        }
        ("createdir", None) => {
            let (path, free) = changeable(resources, from, caller)?;
            if !free {
                return None;
            }
            fs::create_dir(path).ok()
        }
        _ => None,
    }
}

fn directory_exists(resources: &ScriptResources, input: &str) -> bool {
    resolve(resources, input, false).is_some_and(|mount| {
        let root = &mount.entry.definition.root;
        root.join(&mount.relative)
            .canonicalize()
            .is_ok_and(|path| path.starts_with(root) && path.is_dir())
    })
}

pub(super) fn register(lua: &Lua, caller: &str, resources: Rc<ScriptResources>) -> Result<()> {
    let handle = lua.create_function(
        |lua, (methods, display, directory): (Table, mlua::Function, bool)| {
            let handle = if directory {
                lua.create_userdata(Handle::<true>)?
            } else {
                lua.create_userdata(Handle::<false>)?
            };
            handle.set_user_value(methods)?;
            handle.set_nth_user_value(2, display)?;
            Ok(handle)
        },
    )?;
    let owner = caller.to_owned();
    let registry = Rc::clone(&resources);
    let list = lua.create_function(move |lua, (command, direct): (String, bool)| {
        let path = if direct {
            &command
        } else if let Some(path) = command
            .strip_prefix("ls \"")
            .and_then(|v| v.strip_suffix("/\""))
            .or_else(|| {
                command
                    .strip_prefix("dir \"")
                    .and_then(|v| v.strip_suffix("/\" /b"))
            })
        {
            path
        } else {
            return Ok(None);
        };
        let Some(mount) = resolve(&registry, path, true) else {
            if direct
                && !path.contains([':', '\0', '"'])
                && !path.starts_with(['/', '\\'])
                && !path.split(['/', '\\']).any(|segment| segment == "..")
            {
                return lua.create_table().map(Some);
            }
            return Ok(None);
        };
        if !direct && (mount.name.as_ref() != owner || mount.relative.is_empty()) {
            return Ok(None);
        }
        match directory_entries(&mount.entry.definition.root, &mount.relative)? {
            Some(files) => lua.create_sequence_from(files).map(Some),
            None if direct => lua.create_table().map(Some),
            None => Ok(None),
        }
    })?;
    let owner = caller.to_owned();
    let registry = Rc::clone(&resources);
    let open = lua.create_function(move |_, (path, write): (String, bool)| {
        let file = open_file(&registry, &path, write, &owner);
        let writable = file.as_ref().is_some_and(|handle| handle.writer.is_some());
        Ok((file, writable))
    })?;
    let registry = Rc::clone(&resources);
    let owner = caller.to_owned();
    let change = lua.create_function(
        move |_, (operation, from, to): (String, LuaString, Option<LuaString>)| {
            let from = from.to_string_lossy();
            let to = to.map(|to| to.to_string_lossy());
            let done = change_file(&registry, &operation, &from, to.as_deref(), &owner).is_some();
            Ok((
                done,
                !done && operation == "createdir" && directory_exists(&registry, &from),
            ))
        },
    )?;
    let registry = Rc::clone(&resources);
    let size = lua.create_function(move |_, file: UserDataRef<MountedFile>| {
        Ok(file
            .open_read(&registry)
            .and_then(|f| f.metadata().ok())
            .map(|m| m.len()))
    })?;
    let registry = Rc::clone(&resources);
    let read = lua.create_function(
        move |lua, (file, offset, count): (UserDataRef<MountedFile>, u32, Option<u64>)| {
            let Some(mut file) = file.open_read(&registry) else {
                return Ok(None);
            };
            if file.seek(SeekFrom::Start(offset.into())).is_err() {
                return Ok(None);
            }
            let mut bytes = Vec::new();
            #[cfg(test)]
            let file = tests::CountReads(file);
            let mut reader = file.take(count.unwrap_or(u64::MAX).min(MAX_BUFFER_BYTES as u64));
            let result = if count.is_some() {
                reader.read_to_end(&mut bytes)
            } else {
                BufReader::new(reader).read_until(b'\n', &mut bytes)
            };
            if result.is_err() {
                return Ok(None);
            }
            lua.create_string(bytes).map(Some)
        },
    )?;
    let write = lua.create_function(
        move |_, (file, offset, data): (UserDataRef<MountedFile>, Option<u32>, LuaString)| {
            Ok(file.write(&resources, offset, &data.as_bytes()))
        },
    )?;
    let close = lua.create_function(|_, file: AnyUserData| file.destroy())?;
    builtin::VFS.load(lua)?.call::<()>((
        handle,
        list,
        open,
        size,
        read,
        write,
        MAX_BUFFER_BYTES,
        close,
        change,
        crate::scripting::library::metatable_overrides(lua)?,
        lua.create_function(|lua, method| {
            crate::scripting::native_functions::method(lua, &method)
        })?,
        crate::scripting::native_functions::noop(lua)?,
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn display_paths_match_like_their_normalized_form() {
        for display in [
            "C:/server//resources/[x]/a",
            "//host///share//b",
            "a////b",
            "/plain",
        ] {
            let normalized = display.replace("//", "/");
            for input in [
                normalized.clone(),
                format!("{normalized}/file"),
                format!("{display}/file"),
                normalized[..normalized.len() - 1].to_owned(),
            ] {
                assert_eq!(
                    super::strip_display_path(&input, display),
                    input.strip_prefix(&normalized),
                    "{display} {input}"
                );
            }
        }
    }

    use anyhow::Result;
    use std::{cell::Cell, fs, io::Read};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    thread_local! {
        static OPENS: Cell<usize> = const { Cell::new(0) };
        static READS: Cell<usize> = const { Cell::new(0) };
        static BYTES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn record_open() {
        OPENS.set(OPENS.get() + 1);
    }

    pub(super) struct CountReads(pub(super) fs::File);

    impl Read for CountReads {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            READS.set(READS.get() + 1);
            let n = self.0.read(buf)?;
            BYTES.set(BYTES.get() + n);
            Ok(n)
        }
    }

    fn probe(
        input: &str,
        run: impl FnOnce(&mlua::Lua, &std::path::Path) -> Result<()>,
    ) -> Result<()> {
        let directory = tempfile::tempdir()?;
        let resource = directory.path().join("probe");
        fs::create_dir(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        fs::write(resource.join("server.lua"), "")?;
        let path = resource.join("lines.txt");
        fs::write(&path, input)?;
        let mut config = ServerConfig::default();
        config.start_resources.push("probe".into());
        let catalog = ResourceCatalog::discover(directory.path())?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resources = runtime.lifecycle.resources.borrow();
        run(resources[0].test_lua(), &path)
    }

    #[test]
    fn lines_rechecks_path_and_preserves_cursor() -> Result<()> {
        probe("one\ntwo\n", |lua, path| {
            lua.load("f = assert(io.open('@probe/lines.txt')); line = f:lines(); assert(line() == 'one' and f:seek() == 4)").exec()?;
            let old = path.with_extension("old");
            fs::rename(path, &old)?;
            lua.load("assert(line() == nil and f:seek() == 4)").exec()?;
            fs::write(path, "abc\nxyz\n")?;
            lua.load("assert(line() == 'xyz' and f:seek('set', 1) == 1 and f:read(1) == 'b' and line() == 'c')").exec()?;
            fs::write(path, "abc\n123\n")?;
            lua.load("assert(line() == '123' and line() == nil and f:close() and line() == nil)")
                .exec()?;
            Ok(())
        })
    }
}
