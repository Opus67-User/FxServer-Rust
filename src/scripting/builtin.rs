use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock},
};

use mlua::{Function, Lua, LuaOptions, LuaString, Result, StdLib, Table, chunk::ChunkMode};

pub(super) static RESOURCE_BASE: Builtin =
    Builtin::new("Resource base library", include_str!("resource_base.lua"));
pub(super) static VFS: Builtin = Builtin::new(
    "Resource files",
    include_str!("natives/resource_files/vfs.lua"),
);
pub(super) static INVOKER: Builtin =
    Builtin::new("Startup native invoker", include_str!("natives/invoke.lua"));
pub(super) static COORDINATES: Builtin = Builtin::new(
    "Coordinate natives",
    include_str!("natives/coordinates.lua"),
);
pub(super) static MANIFEST: Builtin = Builtin::new(
    "resource manifest metadata",
    include_str!("manifest/metadata.lua"),
);
pub(super) static COROUTINE: Builtin = Builtin::new("coroutine", include_str!("coroutine.lua"));
pub(super) static COLLECTIONS: Builtin =
    Builtin::new("Resource collections", include_str!("collections.lua"));
pub(super) static ITERATION: Builtin = Builtin::new(
    "Vector iteration",
    include_str!("natives/vectors/iteration.lua"),
);

static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

pub(super) fn is_builtin(source: &str) -> bool {
    let names = NAMES.lock().unwrap_or_else(|error| error.into_inner());
    let Some(name) = source.strip_prefix('=') else {
        return false;
    };
    names.as_ref().is_some_and(|names| names.contains(name))
}

macro_rules! load {
    ($lua:expr, $name:literal, $source:expr) => {{
        static CHUNK: $crate::scripting::builtin::Builtin =
            $crate::scripting::builtin::Builtin::new($name, $source);
        CHUNK.load($lua)
    }};
}

pub(super) use load;

pub(super) struct Builtin {
    name: &'static str,
    source: &'static str,
    bytecode: OnceLock<Result<Box<[u8]>>>,
}

pub(super) fn compile(source: &[u8], name: &str) -> Result<Box<[u8]>> {
    thread_local! {
        static COMPILER: Result<Lua> = Lua::new_with(StdLib::STRING, LuaOptions::default());
    }
    COMPILER.with(|compiler| {
        let compiler = compiler.as_ref().map_err(Clone::clone)?;
        let chunk = compiler
            .load(source)
            .set_mode(ChunkMode::Text)
            .set_name(name)
            .into_function()?;
        let strings: Table = compiler.globals().raw_get("string")?;
        let dump: Function = strings.raw_get("dump")?;
        let bytes: LuaString = dump.call(chunk)?;
        Ok(bytes.as_bytes().to_vec().into_boxed_slice())
    })
}

pub(super) fn load_bytecode(lua: &Lua, bytecode: &[u8], name: &str) -> Result<Function> {
    lua.load(bytecode)
        .set_mode(ChunkMode::Binary)
        .set_name(name)
        .into_function()
}

impl Builtin {
    pub(super) const fn new(name: &'static str, source: &'static str) -> Self {
        Self {
            name,
            source,
            bytecode: OnceLock::new(),
        }
    }

    pub(super) fn load(&self, lua: &Lua) -> Result<Function> {
        let bytecode = self.bytecode.get_or_init(|| {
            NAMES
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_or_insert_default()
                .insert(self.name);
            compile(self.source.as_bytes(), &format!("={}", self.name))
        });
        load_bytecode(lua, bytecode.as_deref().map_err(Clone::clone)?, self.name)
    }
}
