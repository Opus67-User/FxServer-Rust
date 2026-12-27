use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock},
};

use mlua::{Function, Lua, LuaOptions, LuaString, Result, StdLib, Table, chunk::ChunkMode};

pub(super) static RESOURCE_BASE: Builtin =
    Builtin::new("Resource base library", include_str!("resource_base.lua"));
const SCHEDULER: &str = "@citizen:/scripting/lua/scheduler.lua";
pub(super) static BOUNDARY: Builtin = Builtin::stock(SCHEDULER, 46, include_str!("boundary.lua"));
pub(super) static AWAIT: Builtin = Builtin::stock(SCHEDULER, 82, include_str!("await.lua"));
pub(super) static EVENT_DISPATCH: Builtin =
    Builtin::stock(SCHEDULER, 142, include_str!("natives/event_dispatch.lua"));
pub(super) static EVENT_HANDLERS: Builtin =
    Builtin::stock(SCHEDULER, 246, include_str!("natives/event_handlers.lua"));
pub(super) static FUNCTION_REFERENCE: Builtin = Builtin::stock(
    SCHEDULER,
    439,
    include_str!("natives/function_reference.lua"),
);
pub(super) static REFERENCE_CALL: Builtin =
    Builtin::stock(SCHEDULER, 470, include_str!("natives/reference_call.lua"));
pub(super) static VFS: Builtin = Builtin::new(
    "Resource files",
    include_str!("natives/resource_files/vfs.lua"),
);
pub(super) static INVOKER: Builtin =
    Builtin::new("Startup native invoker", include_str!("natives/invoke.lua"));
pub(super) static LAZY_NATIVES: Builtin = Builtin::stock(
    "@citizen:/scripting/lua/natives_loader.lua",
    73,
    include_str!("natives/lazy.lua"),
);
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
pub(super) static PROMISE: Builtin = Builtin::stock(
    "@citizen:/scripting/lua/deferred.lua",
    75,
    include_str!("promise.lua"),
);
pub(super) static ITERATION: Builtin = Builtin::new(
    "Vector iteration",
    include_str!("natives/vectors/iteration.lua"),
);
pub(super) static EXPORTS: Builtin =
    Builtin::stock(SCHEDULER, 686, include_str!("natives/exports.lua"));
pub(super) static REFERENCE_WAIT: Builtin =
    Builtin::stock(SCHEDULER, 545, include_str!("natives/reference_wait.lua"));
pub(super) static STATE_BAGS: Builtin =
    Builtin::stock(SCHEDULER, 812, include_str!("natives/state_bags.lua"));
pub(super) static REQUEST: Builtin =
    Builtin::stock(SCHEDULER, 369, include_str!("natives/outbound_http.lua"));
pub(super) static PLAYERS: Builtin =
    Builtin::stock(SCHEDULER, 332, include_str!("natives/players.lua"));

static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

pub(super) fn is_builtin(source: &str) -> bool {
    let names = NAMES.lock().unwrap_or_else(|error| error.into_inner());
    names.as_ref().is_some_and(|names| names.contains(source))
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
    line: usize,
    source: &'static str,
    bytecode: OnceLock<Result<Box<[u8]>>>,
}

impl Builtin {
    pub(super) const fn new(name: &'static str, source: &'static str) -> Self {
        Self::stock(name, 0, source)
    }

    pub(super) const fn stock(name: &'static str, line: usize, source: &'static str) -> Self {
        Self {
            name,
            line,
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
            if self.line == 0 {
                NAMES
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .get_or_insert_default()
                    .insert(self.name);
            }
            let chunk = compiler
                .load("\n".repeat(self.line.saturating_sub(1)) + self.source)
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
