use std::{
    cell::RefCell,
    io::ErrorKind,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, string_argument},
    references::{References, RetainedReference},
};
use crate::resources::{ResourceCatalog, ResourceScan, ScanMessage};

pub(super) const HASH: i64 = 0x636f_097f;
const MAX_PENDING: usize = 4;

pub(in crate::scripting) struct ResourceScans {
    server_root: PathBuf,
    resources_root: PathBuf,
    pending: RefCell<Vec<PendingScan>>,
}

struct PendingScan {
    callback: RetainedReference,
    result: Receiver<anyhow::Result<ResourceScan>>,
}

impl ResourceScans {
    pub(in crate::scripting) fn new(server_root: PathBuf, resources_root: PathBuf) -> Self {
        Self {
            server_root,
            resources_root,
            pending: RefCell::default(),
        }
    }

    pub(in crate::scripting) fn pending(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    fn start(&self, path: PathBuf, callback: RetainedReference) -> mlua::Result<()> {
        let mut pending = self.pending.borrow_mut();
        if pending.len() >= MAX_PENDING {
            return Err(Error::runtime("resource scan queue limit reached"));
        }

        let resources_root = self.resources_root.clone();
        let server_root = self.server_root.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("resource-scan".to_owned())
            .spawn(move || {
                let result = scan(&server_root, &resources_root, &path);
                let _ = sender.send(result);
            })
            .map_err(Error::external)?;
        pending.push(PendingScan {
            callback,
            result: receiver,
        });
        Ok(())
    }

    pub(in crate::scripting) fn deliver(&self, references: &Rc<References>) {
        let mut completed = Vec::new();
        self.pending.borrow_mut().retain_mut(|scan| {
            match scan.result.try_recv() {
                Ok(result) => completed.push((result, scan.callback.resolve())),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => eprintln!("Resource scan worker stopped"),
            }
            false
        });

        for (result, callback) in completed {
            let result = (|| {
                let Some((lua, callback)) = callback? else {
                    return Ok(());
                };
                let result = result.unwrap_or_else(|error| ResourceScan {
                    resources: Default::default(),
                    messages: vec![ScanMessage {
                        kind: "error",
                        resource: String::new(),
                        identifier: "scan_failed",
                        args: Vec::new(),
                        message: error.to_string(),
                    }],
                });
                let report = |result: mlua::Result<MultiValue>| {
                    if let Err(error) = result {
                        eprintln!("Resource scan callback failed: {error:#}");
                    }
                };
                let result = Value::Table(lua_result(&lua, result)?);
                if let Some(result) = references.start_callback(
                    &lua,
                    None,
                    callback,
                    MultiValue::from_vec(vec![result]),
                    report,
                )? {
                    report(result);
                }
                Ok::<_, Error>(())
            })();
            if let Err(error) = result {
                eprintln!("Could not deliver resource scan: {error:#}");
            }
        }
    }
}

fn scan(server_root: &Path, resources_root: &Path, path: &Path) -> anyhow::Result<ResourceScan> {
    let resources_root = resources_root.canonicalize()?;
    let requested = server_root.join(path);
    let canonical = match requested.canonicalize() {
        Ok(canonical) => canonical,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(ResourceScan {
                resources: Default::default(),
                messages: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    anyhow::ensure!(
        canonical.starts_with(resources_root),
        "scan root is outside the configured resources directory"
    );
    let mut result = ResourceCatalog::scan_subtree(&canonical)?;
    for definition in result.resources.values_mut() {
        let relative = definition.root.strip_prefix(&canonical)?;
        definition.display_path = path.join(relative).to_string_lossy().replace('\\', "/");
    }
    Ok(result)
}

fn lua_result(lua: &Lua, result: ResourceScan) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 5)?;
    let directories = lua.create_table_with_capacity(0, result.resources.len())?;
    let count = result.resources.len();
    for (name, resource) in result.resources {
        let detail = lua.create_table_with_capacity(0, 2)?;
        let metadata = lua.create_table()?;
        for (key, values) in resource.metadata.all_entries() {
            let values = values
                .iter()
                .map(|value| lua.create_string(value))
                .collect::<mlua::Result<Vec<_>>>()?;
            metadata.raw_set(lua.create_string(key)?, lua.create_sequence_from(values)?)?;
        }
        detail.raw_set("path", resource.display_path)?;
        detail.raw_set("metadata", metadata)?;
        directories.raw_set(name, detail)?;
    }
    let warnings = lua.create_table_with_capacity(result.messages.len(), 0)?;
    for (index, message) in result.messages.into_iter().enumerate() {
        let warning = lua.create_table_with_capacity(0, 5)?;
        warning.raw_set("type", message.kind)?;
        warning.raw_set("resource", message.resource)?;
        warning.raw_set("identifier", message.identifier)?;
        warning.raw_set("args", lua.create_sequence_from(message.args)?)?;
        warning.raw_set("message", message.message)?;
        warnings.raw_set(index + 1, warning)?;
    }
    table.raw_set("newResources", count)?;
    table.raw_set("updatedResources", 0)?;
    table.raw_set("reloadedResources", 0)?;
    table.raw_set("resources", directories)?;
    table.raw_set("messages", warnings)?;
    Ok(table)
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    scans: Rc<ResourceScans>,
    references: Rc<References>,
    get_reference: &Function,
) -> mlua::Result<Function> {
    let raw = lua.create_function(
        move |_, (path, callback): (Option<LuaString>, Option<LuaString>)| {
            let missing = |index| {
                Error::runtime(format!(
                    "native {HASH:016x}: Argument at index {index} was null."
                ))
            };
            let path = path.ok_or_else(|| missing(0))?;
            let callback = callback.ok_or_else(|| missing(1))?;
            let bytes = path.as_bytes();
            let path = std::str::from_utf8(c_string(&bytes)).map_err(Error::external)?;
            if let Some(callback) = references.retain(c_string(&callback.as_bytes()))? {
                scans.start(PathBuf::from(path), callback)?;
            }
            Ok(false)
        },
    )?;
    let named = lua.load(
        "local raw, convert, ref = ...; return function(path, callback) return raw(convert(path), ref(callback)) end"
    ).set_name("Resource scan native").call::<Function>((&raw, string_argument(lua)?, get_reference))?;
    globals.raw_set("ScanResourceRoot", named)?;
    Ok(raw)
}
