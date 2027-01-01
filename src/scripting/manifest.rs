pub(super) mod admission;
mod globs;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use mlua::{Error, Function, Lua, LuaString, StdLib, Table, Value};
use serde_json::Value as JsonValue;

use super::{
    MAX_SOURCE_BYTES, exec_source, instruction_hook, instruction_triggers, new_limited_vm,
    read_source,
};

const MAX_FILE_SETS: usize = 256;
const MAX_SCRIPTS: usize = 128;
const MAX_METADATA_ENTRIES: usize = 4096;
const MAX_METADATA_BYTES: usize = 1024 * 1024;
const MAX_JSON_DEPTH: usize = 32;

#[derive(Clone, Debug, Default)]
pub(crate) struct Manifest {
    entries: HashMap<Vec<u8>, Vec<Vec<u8>>>,
}

impl Manifest {
    pub(crate) fn entries(&self, key: &[u8]) -> &[Vec<u8>] {
        self.entries.get(key).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn all_entries(&self) -> impl Iterator<Item = (&[u8], &[Vec<u8>])> {
        self.entries
            .iter()
            .map(|(key, values)| (key.as_slice(), values.as_slice()))
    }

    pub(super) fn scripts(&self) -> impl Iterator<Item = &[u8]> {
        self.entries(b"shared_script")
            .iter()
            .chain(self.entries(b"server_script"))
            .map(Vec::as_slice)
    }

    pub(super) fn dependencies(&self) -> impl Iterator<Item = &[u8]> {
        self.entries(b"dependency")
            .iter()
            .chain(self.entries(b"dependencie"))
            .map(Vec::as_slice)
    }
}

#[cfg(any(
    target_os = "linux",
    test,
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
pub(crate) fn read(path: &Path) -> Result<Manifest> {
    evaluate(path, source(path)?, true)
}

pub(crate) fn source(path: &Path) -> Result<Vec<u8>> {
    read_source(path, "Lua", MAX_SOURCE_BYTES)
}

pub(crate) fn evaluate(path: &Path, source: Vec<u8>, try_literals: bool) -> Result<Manifest> {
    let mut manifest = if try_literals && let Some(manifest) = literal_manifest(&source) {
        manifest
    } else {
        evaluate_lua(path, source)?
    };
    if path
        .file_name()
        .is_some_and(|name| name == "fxmanifest.lua")
    {
        manifest
            .entries
            .insert(b"is_cfxv2".to_vec(), vec![b"true".to_vec()]);
    }
    Ok(manifest)
}

pub(crate) fn visit_literals(source: &[u8], mut record: impl FnMut(&[u8], &[u8]) -> bool) -> bool {
    let Ok(source) = std::str::from_utf8(source) else {
        return false;
    };
    source.lines().all(|line| {
        let line = line.trim_ascii();
        if line.is_empty() {
            return true;
        }
        if let Some(comment) = line.strip_prefix("--") {
            return !comment.starts_with('[') && !comment.contains(['\r', '\0']);
        }
        let Some((key, literal)) = line.split_once([' ', '\t']) else {
            return false;
        };
        let literal = literal.trim_ascii_start();
        if matches!(
            key,
            "server_scripts" | "shared_scripts" | "client_scripts" | "files"
        ) {
            let Some(items) = literal.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
                return false;
            };
            let items = items.trim_ascii_end();
            let singular = &key.as_bytes()[..key.len() - 1];
            return items
                .strip_suffix(',')
                .unwrap_or(items)
                .split(',')
                .all(|item| {
                    quoted_literal(item.trim_ascii()).is_some_and(|value| record(singular, value))
                });
        }
        if !matches!(
            key,
            "fx_version"
                | "game"
                | "server_only"
                | "server_script"
                | "shared_script"
                | "client_script"
                | "file"
                | "author"
                | "description"
                | "version"
                | "dependency"
                | "provide"
                | "lua54"
                | "node_version"
                | "ui_page"
                | "resource_manifest_version"
        ) {
            return false;
        }
        quoted_literal(literal).is_some_and(|value| record(key.as_bytes(), value))
    })
}

fn quoted_literal(literal: &str) -> Option<&[u8]> {
    let quote @ ('\'' | '"') = literal.chars().next()? else {
        return None;
    };
    let value = literal[1..].strip_suffix(quote)?;
    (!value.contains([quote, '\\', '\r', '\0'])).then_some(value.as_bytes())
}

fn literal_manifest(source: &[u8]) -> Option<Manifest> {
    if source.len() > 16 * 1024 {
        return None;
    }
    let mut manifest = Manifest::default();
    let mut declarations = 0;
    visit_literals(source, |key, value| {
        declarations += 1;
        if declarations > MAX_SCRIPTS {
            return false;
        }
        manifest
            .entries
            .entry(key.to_vec())
            .or_default()
            .push(value.to_vec());
        true
    })
    .then_some(manifest)
}

fn evaluate_lua(path: &Path, source: Vec<u8>) -> Result<Manifest> {
    let lua = new_limited_vm()?;
    register_coroutines(&lua)?;
    lua.globals().raw_set("load", Value::Nil)?;
    let metadata = Rc::new(RefCell::new(Manifest::default()));
    let entries = Rc::clone(&metadata);
    let mut count = 0;
    let mut size = 0;
    let mut script_count = 0;
    let record = lua.create_function_mut(move |_, (key, value): (LuaString, LuaString)| {
        let key_bytes = key.as_bytes();
        let value_bytes = value.as_bytes();
        let key = c_string(&key_bytes);
        let value = c_string(&value_bytes);
        if key.eq_ignore_ascii_case(b"is_cfxv2") {
            return Ok(());
        }
        count += 1;
        size += key.len() + value.len();
        if count > MAX_METADATA_ENTRIES || size > MAX_METADATA_BYTES {
            return Err(Error::runtime("resource manifest metadata limit exceeded"));
        }
        if matches!(key, b"server_script" | b"shared_script") {
            script_count += 1;
            if script_count > MAX_SCRIPTS {
                return Err(Error::runtime(format!(
                    "manifest declares more than {MAX_SCRIPTS} Lua scripts"
                )));
            }
        }
        entries
            .borrow_mut()
            .entries
            .entry(key.to_vec())
            .or_default()
            .push(value.to_vec());
        Ok(())
    })?;
    super::json::register(&lua)?;
    let json: Table = lua.globals().raw_get("json")?;
    json.raw_set(
        "encode",
        lua.create_function(|_, value: Value| {
            let mut budget = MAX_METADATA_BYTES;
            let value = json_value(value, 0, &mut budget)?;
            serde_json::to_string(&value).map_err(Error::external)
        })?,
    )?;
    lua.globals().raw_set("AddMetaData", record)?;

    super::builtin::MANIFEST.load(&lua)?.call::<()>(())?;

    exec_source(&lua, path, None, source)?;
    Ok(std::mem::take(&mut *metadata.borrow_mut()))
}

fn register_coroutines(lua: &Lua) -> mlua::Result<()> {
    lua.load_std_libs(StdLib::COROUTINE)?;
    let coroutine: Table = lua.globals().raw_get("coroutine")?;
    let create = lua.create_function(|lua, callback: Function| {
        let thread = lua.create_thread(callback)?;
        thread.set_hook(instruction_triggers(), instruction_hook)?;
        Ok(thread)
    })?;
    coroutine.raw_set("create", create)?;
    super::builtin::load!(
        lua,
        "manifest.coroutine",
        r#"
local coroutine, error = ...
local create, resume = coroutine.create, coroutine.resume
local function results(ok, ...)
    if not ok then error((...), 0) end
    return ...
end
function coroutine.wrap(callback)
    local thread = create(callback)
    return function(...) return results(resume(thread, ...)) end
end
"#
    )?
    .call((coroutine, lua.globals().raw_get::<Function>("error")?))
}

fn c_string(value: &[u8]) -> &[u8] {
    value.split(|&byte| byte == 0).next().unwrap_or_default()
}

fn json_value(value: Value, depth: usize, budget: &mut usize) -> mlua::Result<JsonValue> {
    if depth == MAX_JSON_DEPTH {
        return Err(Error::runtime("resource manifest JSON limit exceeded"));
    }
    consume_json_budget(budget, 32)?;
    match value {
        Value::Nil => Ok(JsonValue::Null),
        Value::Boolean(value) => Ok(value.into()),
        Value::Integer(value) => Ok(value.into()),
        Value::Number(value) => Ok(value.into()),
        Value::String(value) => {
            let value = value.to_str()?;
            consume_json_budget(budget, value.len())?;
            Ok(value.to_string().into())
        }
        Value::Table(table) => json_table(table, depth + 1, budget),
        value => Err(Error::runtime(format!(
            "cannot encode {} as manifest JSON",
            value.type_name()
        ))),
    }
}

fn json_table(table: Table, depth: usize, budget: &mut usize) -> mlua::Result<JsonValue> {
    let count = table.raw_len();
    if count > MAX_METADATA_ENTRIES {
        return Err(Error::runtime("resource manifest JSON limit exceeded"));
    }
    let shape = table
        .metatable()
        .map(|metatable| metatable.raw_get::<Option<LuaString>>("__jsontype"))
        .transpose()?
        .flatten();
    let is_array = match shape.as_ref().map(LuaString::as_bytes).as_deref() {
        Some(b"array") => true,
        Some(b"object") => false,
        _ => count != 0 || table.is_empty(),
    };
    if is_array {
        let mut values = Vec::new();
        for index in 1..=count {
            values.push(json_value(table.raw_get::<Value>(index)?, depth, budget)?);
        }
        return Ok(JsonValue::Array(values));
    }

    let mut values = serde_json::Map::new();
    for entry in table.pairs::<Value, Value>() {
        let (key, value) = entry?;
        let Value::String(key) = key else {
            continue;
        };
        let key = key.to_str()?;
        consume_json_budget(budget, key.len())?;
        values.insert(key.to_string(), json_value(value, depth, budget)?);
    }
    Ok(JsonValue::Object(values))
}

fn consume_json_budget(budget: &mut usize, bytes: usize) -> mlua::Result<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or_else(|| Error::runtime("resource manifest JSON limit exceeded"))?;
    Ok(())
}

fn manifest_pattern(name: &str) -> &str {
    if !name.contains(['*', '?']) {
        return name;
    }
    let name = name.strip_prefix('/').unwrap_or(name);
    if name.ends_with("**/") {
        &name[..name.len() - 1]
    } else {
        name
    }
}

pub(super) fn script_paths(root: &Path, name: &str) -> Result<Vec<PathBuf>> {
    let path = script_path(name)?;
    if cfg!(windows) || name.contains(['*', '?']) {
        globs::expand(root, manifest_pattern(name))
    } else {
        Ok(vec![path])
    }
}

pub(super) fn script_path(name: &str) -> mlua::Result<PathBuf> {
    let path = relative_path(manifest_pattern(name))?;
    if !name.contains(['*', '?'])
        && !name.contains(".lua")
        && !super::csharp::assembly(name)
        && !super::node::javascript(name)
    {
        return Err(Error::runtime(format!(
            "script {name:?} must be a .lua file or JavaScript source"
        )));
    }
    Ok(path)
}

pub(crate) fn file_paths(root: &Path, name: &str) -> Result<Vec<PathBuf>> {
    let name = manifest_pattern(name);
    let path = relative_path(name)?;
    if name.contains(['*', '?']) {
        globs::expand(root, name)
    } else {
        Ok(vec![path])
    }
}

pub(crate) fn file_sets(
    resource: &str,
    root: &Path,
    metadata: &Manifest,
) -> Result<BTreeMap<String, BTreeSet<PathBuf>>> {
    let names = metadata.entries(b"file_set");
    let contents = metadata.entries(b"file_set_extra");
    let mut sets = BTreeMap::new();
    if names.len() != contents.len() {
        crate::console::info!(
            "Warning: {resource} has a file_set without a list of files, so its file sets are skipped"
        );
        return Ok(sets);
    }
    ensure!(names.len() <= MAX_FILE_SETS, "too many file sets");
    for (name, patterns) in names.iter().zip(contents) {
        let Ok(JsonValue::Array(patterns)) = serde_json::from_slice(patterns) else {
            continue;
        };
        let name = std::str::from_utf8(name).context("invalid file set name")?;
        ensure!(
            !name.is_empty() && !name.contains(['/', '\\']),
            "file set {name:?} needs a name without slashes"
        );
        let mut paths = BTreeSet::new();
        for pattern in patterns.iter().filter_map(JsonValue::as_str) {
            if !pattern.starts_with('@') {
                paths.extend(file_paths(root, pattern)?);
            }
        }
        sets.insert(format!("{name}.rpf"), paths);
    }
    Ok(sets)
}

pub(crate) fn relative_path(name: &str) -> mlua::Result<PathBuf> {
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
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_coroutines_run_within_the_instruction_limit() -> Result<()> {
        let path = Path::new("fxmanifest.lua");
        let source = b"local next = coroutine.wrap(function() for i = 1, 2 do coroutine.yield(i) end end)\nserver_script(next()..'.lua')\nserver_script(next()..'.lua')";
        let manifest = evaluate_lua(path, source.to_vec())?;
        assert_eq!(
            manifest.entries[b"server_script".as_slice()],
            [b"1.lua".to_vec(), b"2.lua".to_vec()]
        );
        for endless in [
            "coroutine.wrap(function() while true do end end)()",
            "while true do coroutine.resume(coroutine.create(function() while true do end end)) end",
            "coroutine.wrap(function() pcall(function() while true do end end) while true do end end)()",
        ] {
            assert!(evaluate_lua(path, endless.into()).is_err(), "{endless}");
        }
        Ok(())
    }

    #[test]
    fn literal_metadata_matches_lua_and_falls_back_on_ambiguous_input() -> Result<()> {
        let source = b"fx_version 'cerulean'\r\ngame \"gta5\"\nserver_script 'a.lua'\nserver_script\t'b.lua'\nshared_script ''\nauthor 'O\"Neil'\nprovide 'alias'\nresource_manifest_version 'legacy'\nnode_version '22'";
        let path = Path::new("fxmanifest.lua");
        assert_eq!(
            literal_manifest(source).unwrap().entries,
            evaluate_lua(path, source.to_vec())?.entries
        );
        for dynamic in [
            "game 'a' 'b'",
            "game 'a\\0b'",
            "game 'a\0b'",
            "game 'a\rb'",
            "game 'a' --[[",
            "games {'gta5'}",
            "error 'failed'",
            "local a='a'\ngame(a)",
            "game 'x'..'y'",
            "game 'a'\nis_cfxv2 'no'",
        ] {
            assert!(
                literal_manifest(dynamic.as_bytes()).is_none(),
                "{dynamic:?}"
            );
        }
        let excess = "server_script 'a.lua'\n".repeat(MAX_SCRIPTS + 1);
        assert!(evaluate(path, excess.into_bytes(), true).is_err());
        let dynamic = b"game 'gta5'\nlocal x = 'runtime'\ndescription(x)";
        assert_eq!(
            evaluate(path, dynamic.to_vec(), true)?.entries,
            evaluate(path, dynamic.to_vec(), false)?.entries
        );
        Ok(())
    }

    #[test]
    fn manifests_decode_json_and_ignore_invalid_input() -> Result<()> {
        let source = br#"local data = json.decode('{"a":["x","y"],"b":{"c":"z"},"d":null}')
author(data.a[2] .. data.b.c .. tostring(data.d))
description(tostring((json.decode('{"broken'))))
version(json.encode({1, 2}))"#;
        let manifest = evaluate_lua(Path::new("fxmanifest.lua"), source.to_vec())?;
        for (key, value) in [
            (b"author".as_slice(), b"yznil".as_slice()),
            (b"description", b"nil"),
            (b"version", b"[1,2]"),
        ] {
            assert_eq!(manifest.entries[key], [value.to_vec()]);
        }
        Ok(())
    }

    #[test]
    fn literal_lists_preserve_metadata_order_and_reject_dynamic_syntax() -> Result<()> {
        let path = Path::new("fxmanifest.lua");
        let source = b"-- Scripts\r\nserver_scripts {'a.lua', \"b.lua\", 'a.lua', }\nshared_scripts { 'shared.lua' }\nserver_script 'end.lua'\nclient_scripts {''}\nfiles {'x', 'y'}\n";
        assert_eq!(
            literal_manifest(source).unwrap().entries,
            evaluate_lua(path, source.to_vec())?.entries
        );
        for dynamic in [
            "server_scripts {'a.lua' .. suffix}",
            "server_scripts {'a.lua', ['name']='x'}",
            "files {nil, 'b'}",
            "files {'a,b'}",
            "server_scripts {'a.lua',, 'b.lua'}",
            "server_scripts {'a.lua', {'b.lua'}}",
            "files {'x'} 'extra'",
            "files {'x'}; print 'changed'",
            "files {'a\\nb'}",
            "files {'a\0b'}",
            "files {'a\rb'}",
            "client_scripts {\n 'x'\n}",
            "-- comment\rauthor 'hidden'",
            "--[[\nfiles {'not_loaded'}\n--]]",
            "--[==[\nfiles {'not_loaded'}\n--]==]",
        ] {
            assert!(
                literal_manifest(dynamic.as_bytes()).is_none(),
                "{dynamic:?}"
            );
        }
        let declarations = format!("server_scripts {{ {} }}", "'a.lua',".repeat(MAX_SCRIPTS));
        assert_eq!(
            literal_manifest(declarations.as_bytes())
                .unwrap()
                .scripts()
                .count(),
            MAX_SCRIPTS
        );
        let excess = format!("{declarations}\nshared_scripts {{ 'last.lua' }}");
        assert!(literal_manifest(excess.as_bytes()).is_none());
        assert!(evaluate(path, excess.into_bytes(), true).is_err());
        let dynamic = b"files {'x', 'y'}\nlocal z = 'runtime'\nfile(z)";
        assert_eq!(
            evaluate(path, dynamic.to_vec(), true)?.entries,
            evaluate(path, dynamic.to_vec(), false)?.entries
        );
        Ok(())
    }

    #[test]
    fn preserves_manifest_entries_and_groups_shared_scripts_before_server_scripts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("fxmanifest.lua");
        std::fs::write(
            &path,
            r#"
server_script 'server.lua'
custom('first')
shared_scripts {'shared.lua', 'more.lua', comment = 'ignored'}
customs {'second', 3}
data_file 'DLC_FILE' {'one', 'two', extra = 'ignored'}
AddMetaData('custom', 'last\0ignored')
is_cfxv2('forged')
"#,
        )?;
        let metadata = read(&path)?;
        assert_eq!(
            metadata.entries(b"custom"),
            [
                b"first".to_vec(),
                b"second".to_vec(),
                b"3".to_vec(),
                b"last".to_vec()
            ]
        );
        assert_eq!(
            metadata.entries(b"data_file_extra"),
            [br#"["one","two"]"#.to_vec()]
        );
        assert_eq!(metadata.entries(b"is_cfxv2"), [b"true".to_vec()]);
        assert!(
            metadata
                .scripts()
                .eq([b"shared.lua".as_slice(), b"more.lua", b"server.lua",])
        );
        Ok(())
    }

    #[test]
    fn rejects_non_local_paths_and_unsupported_script_types() {
        for (path, expected) in [
            ("../other.lua", "local relative path"),
            ("dir\\..\\other.lua", "local relative path"),
            ("/etc/other.lua", "local relative path"),
            ("C:\\other.lua", "local relative path"),
            ("server.txt", "must be a .lua file or JavaScript source"),
        ] {
            let error = script_path(path).unwrap_err().to_string();
            assert!(error.contains(expected), "{path}: {error}");
        }
        assert_eq!(
            script_path("./scripts/server.lua").unwrap(),
            PathBuf::from("scripts").join("server.lua")
        );
    }

    #[cfg(windows)]
    #[test]
    fn literal_and_glob_script_names_match_directory_entry_case() -> Result<()> {
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("Main.lua"), "print('HIT')")?;
        for pattern in ["Main.lua", "M*.lua"] {
            assert_eq!(
                script_paths(root.path(), pattern)?,
                [PathBuf::from("Main.lua")]
            );
        }
        for pattern in ["main.lua", "m*.lua", "missing.lua"] {
            assert!(script_paths(root.path(), pattern)?.is_empty(), "{pattern}");
        }
        Ok(())
    }

    #[test]
    fn expands_sorted_byte_wildcards_and_recursive_globs() -> Result<()> {
        let root = tempfile::tempdir()?;
        for path in [
            "top/b.lua",
            "top/a.lua",
            "top/fake.lua.txt",
            "top/é.lua",
            "top/xy.lua",
            "top/.hidden.lua",
            "top/nested/c.lua",
            "top/nested.lua",
            "Other/A.lua",
        ] {
            let file = root.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(file, "")?;
        }

        assert_eq!(
            script_paths(root.path(), "top/*.lua")?,
            [
                PathBuf::from("top/.hidden.lua"),
                PathBuf::from("top/a.lua"),
                PathBuf::from("top/b.lua"),
                PathBuf::from("top/nested.lua"),
                PathBuf::from("top/xy.lua"),
                PathBuf::from("top/é.lua"),
            ]
        );
        assert_eq!(
            script_paths(root.path(), "top/*")?,
            [
                PathBuf::from("top/.hidden.lua"),
                PathBuf::from("top/a.lua"),
                PathBuf::from("top/b.lua"),
                PathBuf::from("top/fake.lua.txt"),
                PathBuf::from("top/nested.lua"),
                PathBuf::from("top/xy.lua"),
                PathBuf::from("top/é.lua"),
            ]
        );
        assert_eq!(
            script_paths(root.path(), "top/?.lua")?,
            [PathBuf::from("top/a.lua"), PathBuf::from("top/b.lua")]
        );
        assert_eq!(
            script_paths(root.path(), "top/??.lua")?,
            [PathBuf::from("top/xy.lua"), PathBuf::from("top/é.lua")]
        );
        assert_eq!(
            script_paths(root.path(), "Other/A.lua")?,
            [PathBuf::from("Other").join("A.lua")]
        );
        assert_eq!(
            script_paths(root.path(), "top/**/*.lua")?,
            [
                PathBuf::from("top/.hidden.lua"),
                PathBuf::from("top/a.lua"),
                PathBuf::from("top/b.lua"),
                PathBuf::from("top/nested.lua"),
                PathBuf::from("top/nested/c.lua"),
                PathBuf::from("top/xy.lua"),
                PathBuf::from("top/é.lua"),
            ]
        );
        assert_eq!(
            script_paths(root.path(), "top/**.lua")?,
            [
                PathBuf::from("top/.hidden.lua"),
                PathBuf::from("top/a.lua"),
                PathBuf::from("top/b.lua"),
                PathBuf::from("top/nested.lua"),
                PathBuf::from("top/nested/c.lua"),
                PathBuf::from("top/xy.lua"),
                PathBuf::from("top/é.lua"),
            ]
        );
        assert_eq!(
            script_paths(root.path(), "top/**/**/c.lua")?,
            [PathBuf::from("top/nested/c.lua")]
        );
        assert!(script_paths(root.path(), "top/**/C.lua")?.is_empty());
        assert!(script_paths(root.path(), "absent/*.lua")?.is_empty());
        assert_eq!(
            script_paths(root.path(), "top/**")?,
            [
                PathBuf::from("top/.hidden.lua"),
                PathBuf::from("top/a.lua"),
                PathBuf::from("top/b.lua"),
                PathBuf::from("top/fake.lua.txt"),
                PathBuf::from("top/nested.lua"),
                PathBuf::from("top/nested/c.lua"),
                PathBuf::from("top/xy.lua"),
                PathBuf::from("top/é.lua"),
            ]
        );
        Ok(())
    }

    #[test]
    fn manifest_globs_stay_relative_to_the_resource() -> Result<()> {
        let root = tempfile::tempdir()?;
        for name in ["shared/weather.lua", "web/images/items/bread.png"] {
            let path = root.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, "")?;
        }
        assert_eq!(
            script_paths(root.path(), "/shared/**")?,
            [PathBuf::from("shared/weather.lua")]
        );
        assert_eq!(
            file_paths(root.path(), "web/images/**/")?,
            [PathBuf::from("web/images/items/bread.png")]
        );
        for name in [
            "/../**",
            "//server/**",
            "/C:/dir/**",
            "web/images/**//",
            "/etc/passwd",
        ] {
            assert!(file_paths(root.path(), name).is_err(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn applies_stock_wildcard_directory_truncation() -> Result<()> {
        let root = tempfile::tempdir()?;
        for path in ["choose/x.lua", "choos/x.lua", "choosee/x.lua"] {
            let file = root.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(file, "")?;
        }
        assert_eq!(
            script_paths(root.path(), "choose*/*.lua")?,
            [PathBuf::from("choose/x.lua")]
        );
        assert_eq!(
            script_paths(root.path(), "cho*se/*.lua")?,
            [PathBuf::from("choos/x.lua")]
        );
        assert!(script_paths(root.path(), "choos?/x.lua")?.is_empty());
        Ok(())
    }
}
