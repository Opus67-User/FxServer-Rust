use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use mlua::{Error, LuaString, Table, Value};

use super::{exec_file, new_vm};

const MAX_SCRIPTS: usize = 128;
pub(super) type Metadata = HashMap<Vec<u8>, Vec<Vec<u8>>>;

pub(super) struct Manifest {
    pub(super) scripts: Vec<PathBuf>,
    pub(super) metadata: Metadata,
}

pub(super) fn read(path: &Path) -> Result<Manifest> {
    read_inner(path, true)
}

pub(super) fn read_metadata(path: &Path) -> Result<Metadata> {
    Ok(read_inner(path, false)?.metadata)
}

fn read_inner(path: &Path, collect_scripts: bool) -> Result<Manifest> {
    let lua = new_vm()?;
    let globals = lua.globals();
    let scripts = Rc::new(RefCell::new(Vec::new()));
    let metadata = Rc::new(RefCell::new(HashMap::<Vec<u8>, Vec<Vec<u8>>>::new()));

    for key in ["server_script", "shared_script"] {
        let scripts = Rc::clone(&scripts);
        let values = Rc::clone(&metadata);
        let metadata_name = key.as_bytes().to_vec();
        globals.raw_set(
            key,
            lua.create_function(move |_, name: Value| {
                if let Value::String(value) = &name {
                    values
                        .borrow_mut()
                        .entry(metadata_name.clone())
                        .or_default()
                        .push(c_string(&value.as_bytes()));
                }
                if collect_scripts {
                    let name = match name {
                        Value::String(value) => value.to_str()?.to_owned(),
                        _ => return Err(Error::runtime("script name must be a string")),
                    };
                    push_script(&mut scripts.borrow_mut(), &name)?;
                }
                Ok(())
            })?,
        )?;
    }
    for key in ["server_scripts", "shared_scripts"] {
        let scripts = Rc::clone(&scripts);
        let values = Rc::clone(&metadata);
        let metadata_name = key.strip_suffix('s').unwrap_or(key).as_bytes().to_vec();
        globals.raw_set(
            key,
            lua.create_function(move |_, entries: Table| {
                let count = entries.raw_len();
                let mut keys = 0;
                for entry in entries.pairs::<Value, Value>() {
                    let (key, _) = entry?;
                    if !matches!(key, Value::Integer(index) if index > 0 && index <= count as i64) {
                        return Err(Error::runtime(
                            "script list must be a sequence of file names",
                        ));
                    }
                    keys += 1;
                }
                if keys != count {
                    return Err(Error::runtime(
                        "script list must be a sequence of file names",
                    ));
                }
                if collect_scripts && count > MAX_SCRIPTS - scripts.borrow().len() {
                    return Err(too_many_scripts());
                }
                let mut scripts = scripts.borrow_mut();
                for index in 1..=count {
                    let value = entries.raw_get::<Value>(index)?;
                    if let Value::String(value) = &value {
                        values
                            .borrow_mut()
                            .entry(metadata_name.clone())
                            .or_default()
                            .push(c_string(&value.as_bytes()));
                    }
                    if collect_scripts {
                        let value = match value {
                            Value::String(value) => value.to_str()?.to_owned(),
                            _ => return Err(Error::runtime("script name must be a string")),
                        };
                        push_script(&mut scripts, &value)?;
                    }
                }
                Ok(())
            })?,
        )?;
    }

    for key in [
        "fx_version",
        "resource_manifest_version",
        "game",
        "games",
        "author",
        "description",
        "version",
        "lua54",
        "client_script",
        "client_scripts",
        "file",
        "files",
        "server_only",
    ] {
        let values = Rc::clone(&metadata);
        let metadata_name = key.as_bytes().to_vec();
        globals.raw_set(
            key,
            lua.create_function(move |_, args: mlua::MultiValue| {
                let mut entries = Vec::new();
                for value in args {
                    match value {
                        Value::String(value) => entries.push(c_string(&value.as_bytes())),
                        Value::Integer(value) => entries.push(value.to_string().into_bytes()),
                        Value::Number(value) => entries.push(value.to_string().into_bytes()),
                        Value::Boolean(value) => entries.push(value.to_string().into_bytes()),
                        Value::Table(table) => {
                            for value in table.sequence_values::<LuaString>() {
                                entries.push(value?.as_bytes().to_vec());
                            }
                        }
                        _ => {}
                    }
                }
                values
                    .borrow_mut()
                    .entry(metadata_name.clone())
                    .or_default()
                    .extend(entries);
                Ok(())
            })?,
        )?;
    }
    let values = Rc::clone(&metadata);
    let metatable = lua.create_table()?;
    metatable.raw_set(
        "__index",
        lua.create_function(move |lua, (_, key): (Table, mlua::LuaString)| {
            let values = Rc::clone(&values);
            let metadata_name = key.as_bytes().to_vec();
            lua.create_function(move |_, args: mlua::MultiValue| {
                let mut entries = Vec::new();
                for value in args {
                    match value {
                        Value::String(value) => entries.push(c_string(&value.as_bytes())),
                        Value::Integer(value) => entries.push(value.to_string().into_bytes()),
                        Value::Number(value) => entries.push(value.to_string().into_bytes()),
                        Value::Boolean(value) => entries.push(value.to_string().into_bytes()),
                        _ => {}
                    }
                }
                values
                    .borrow_mut()
                    .entry(metadata_name.clone())
                    .or_default()
                    .extend(entries);
                Ok(())
            })
        })?,
    )?;
    globals.set_metatable(Some(metatable))?;
    exec_file(&lua, path)?;
    Ok(Manifest {
        scripts: std::mem::take(&mut *scripts.borrow_mut()),
        metadata: std::mem::take(&mut *metadata.borrow_mut()),
    })
}

fn c_string(value: &[u8]) -> Vec<u8> {
    value
        .split(|byte| *byte == 0)
        .next()
        .unwrap_or_default()
        .to_vec()
}

fn push_script(scripts: &mut Vec<PathBuf>, name: &str) -> mlua::Result<()> {
    if scripts.len() == MAX_SCRIPTS {
        return Err(too_many_scripts());
    }
    scripts.push(script_path(name)?);
    Ok(())
}

fn too_many_scripts() -> Error {
    Error::runtime(format!(
        "manifest declares more than {MAX_SCRIPTS} Lua scripts"
    ))
}

fn script_path(name: &str) -> mlua::Result<PathBuf> {
    if name.starts_with('@') {
        return Err(Error::runtime(format!(
            "cross-resource script {name:?} is unsupported"
        )));
    }
    if name.contains(['*', '?']) {
        return Err(Error::runtime(format!(
            "script glob {name:?} is unsupported"
        )));
    }
    let mut path = PathBuf::new();
    for segment in name.split(['/', '\\']) {
        if segment.is_empty() || segment == ".." || segment.contains([':', '\0']) {
            return Err(Error::runtime(format!(
                "script {name:?} must use a local relative path"
            )));
        }
        if segment != "." {
            path.push(segment);
        }
    }
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
    {
        return Err(Error::runtime(format!(
            "script {name:?} must be a .lua file"
        )));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_local_paths_and_unsupported_script_types() {
        for (path, expected) in [
            ("../other.lua", "local relative path"),
            ("dir\\..\\other.lua", "local relative path"),
            ("/etc/other.lua", "local relative path"),
            ("C:\\other.lua", "local relative path"),
            ("@other/server.lua", "cross-resource script"),
            ("scripts/*.lua", "script glob"),
            ("server.js", "must be a .lua file"),
        ] {
            let error = script_path(path).unwrap_err().to_string();
            assert!(error.contains(expected), "{path}: {error}");
        }
        assert_eq!(
            script_path("./scripts/server.lua").unwrap(),
            PathBuf::from("scripts").join("server.lua")
        );
    }

    #[test]
    fn reads_metadata_values_in_declaration_order() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fxmanifest.lua");
        std::fs::write(
            &path,
            "author 'Ada'\nauthor 'Grace'\nversion '1.2'\nserver_script 'main.lua'",
        )
        .unwrap();

        let manifest = read(&path).unwrap();

        assert_eq!(
            manifest.metadata[b"author".as_slice()],
            [b"Ada".to_vec(), b"Grace".to_vec()]
        );
        assert_eq!(manifest.metadata[b"version".as_slice()], [b"1.2".to_vec()]);
        assert_eq!(manifest.scripts, [PathBuf::from("main.lua")]);
    }
}
