use std::{
    collections::HashSet,
    ffi::CStr,
    sync::{Mutex, OnceLock},
};

use mlua::{Function, Lua, LuaOptions, LuaString, Result, StdLib, Table, chunk::ChunkMode};

pub(super) static RESOURCE_BASE: Builtin =
    Builtin::new("Resource base library", include_str!("resource_base.lua"));
pub(super) static EVENTS: Builtin =
    Builtin::new("Local event handlers", include_str!("natives/events.lua"));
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
pub(super) static PROMISE: Builtin = Builtin::new("Citizen.Await", include_str!("promise.lua"));
pub(super) static ITERATION: Builtin = Builtin::new(
    "Vector iteration",
    include_str!("natives/vectors/iteration.lua"),
);
pub(super) static EXPORTS: Builtin =
    Builtin::new("Resource exports", include_str!("natives/exports.lua"));
pub(super) static REFERENCE_WAIT: Builtin = Builtin::new(
    "Await function reference",
    include_str!("natives/reference_wait.lua"),
);
pub(super) static STATE_BAGS: Builtin =
    Builtin::new("State bag helpers", include_str!("natives/state_bags.lua"));
pub(super) static REQUEST: Builtin =
    Builtin::new("Outbound HTTP", include_str!("natives/outbound_http.lua"));
pub(super) static PLAYERS: Builtin =
    Builtin::new("Server player helpers", include_str!("natives/players.lua"));

static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

/// Scripts see built-in Lua code as native code.
pub(super) fn is_builtin(source: &CStr) -> bool {
    let names = NAMES.lock().unwrap_or_else(|error| error.into_inner());
    source
        .to_str()
        .is_ok_and(|source| names.as_ref().is_some_and(|names| names.contains(source)))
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

impl Builtin {
    pub(super) const fn new(name: &'static str, source: &'static str) -> Self {
        Self {
            name,
            source,
            bytecode: OnceLock::new(),
        }
    }

    fn compile(&self) -> Result<Box<[u8]>> {
        thread_local! {
            static COMPILER: Result<Lua> = Lua::new_with(StdLib::STRING, LuaOptions::default());
        }
        COMPILER.with(|compiler| {
            let compiler = compiler.as_ref().map_err(Clone::clone)?;
            NAMES
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_or_insert_default()
                .insert(self.name);
            let chunk = compiler
                .load(self.source)
                .set_mode(ChunkMode::Text)
                .set_name(self.name)
                .into_function()?;
            let strings: Table = compiler.globals().raw_get("string")?;
            let dump: Function = strings.raw_get("dump")?;
            let bytes: LuaString = dump.call(chunk)?;
            Ok(bytes.as_bytes().to_vec().into_boxed_slice())
        })
    }

    pub(super) fn load(&self, lua: &Lua) -> Result<Function> {
        let bytes = self
            .bytecode
            .get_or_init(|| self.compile())
            .as_deref()
            .map_err(Clone::clone)?;
        lua.load(bytes)
            .set_mode(ChunkMode::Binary)
            .set_name(self.name)
            .into_function()
    }
}
