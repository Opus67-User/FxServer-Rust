use std::sync::OnceLock;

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

pub(super) struct Builtin {
    name: &'static str,
    source: &'static str,
    bytecode: OnceLock<Result<Box<[u8]>>>,
}

impl Builtin {
    const fn new(name: &'static str, source: &'static str) -> Self {
        Self {
            name,
            source,
            bytecode: OnceLock::new(),
        }
    }

    fn compile(&self) -> Result<Box<[u8]>> {
        let compiler = Lua::new_with(StdLib::STRING, LuaOptions::default())?;
        let chunk = compiler
            .load(self.source)
            .set_mode(ChunkMode::Text)
            .set_name(self.name)
            .into_function()?;
        let strings: Table = compiler.globals().raw_get("string")?;
        let dump: Function = strings.raw_get("dump")?;
        let bytes: LuaString = dump.call(chunk)?;
        Ok(bytes.as_bytes().to_vec().into_boxed_slice())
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
