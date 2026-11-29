use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use mlua::{Error, Table, Value};

use super::{exec_file, new_vm};

const MAX_SCRIPTS: usize = 128;

pub(super) fn read(path: &Path) -> Result<Vec<PathBuf>> {
    let lua = new_vm()?;
    let globals = lua.globals();
    let scripts = Rc::new(RefCell::new(Vec::new()));

    for key in ["server_script", "shared_script"] {
        let scripts = Rc::clone(&scripts);
        globals.raw_set(
            key,
            lua.create_function(move |_, name: String| {
                push_script(&mut scripts.borrow_mut(), &name)
            })?,
        )?;
    }
    for key in ["server_scripts", "shared_scripts"] {
        let scripts = Rc::clone(&scripts);
        globals.raw_set(
            key,
            lua.create_function(move |_, entries: Table| {
                let mut scripts = scripts.borrow_mut();
                let count = entries.raw_len();
                if count > MAX_SCRIPTS - scripts.len() {
                    return Err(too_many_scripts());
                }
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
                for index in 1..=count {
                    push_script(&mut scripts, &entries.raw_get::<String>(index)?)?;
                }
                Ok(())
            })?,
        )?;
    }

    let metadata = lua.create_function(|_, _: Value| Ok(()))?;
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
        globals.raw_set(key, metadata.clone())?;
    }
    exec_file(&lua, path)?;
    Ok(std::mem::take(&mut *scripts.borrow_mut()))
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
}
