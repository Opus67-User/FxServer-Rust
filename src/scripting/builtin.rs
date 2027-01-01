use std::{
    collections::HashSet,
    ffi::{CString, c_char, c_int, c_void},
    sync::{Mutex, OnceLock},
};

use mlua::{Error, Function, Lua, LuaOptions, Result, StdLib, chunk::ChunkMode, ffi};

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
    chunk: OnceLock<Result<StaticChunk>>,
}

unsafe extern "C-unwind" {
    fn lua_loadstatic(
        state: *mut ffi::lua_State,
        chunk: *const c_char,
        size: usize,
        name: *const c_char,
    ) -> c_int;
}

const DUMP_STATIC: c_int = 2;

unsafe extern "C-unwind" fn append_chunk(
    _: *mut ffi::lua_State,
    bytes: *const c_void,
    size: usize,
    output: *mut c_void,
) -> c_int {
    let (output, bytes) = unsafe {
        (
            &mut *output.cast::<Vec<u8>>(),
            std::slice::from_raw_parts(bytes.cast::<u8>(), size),
        )
    };
    output.extend_from_slice(bytes);
    0
}

fn dump(source: &[u8], name: &str, kind: c_int) -> Result<Vec<u8>> {
    thread_local! {
        static COMPILER: Result<Lua> = Lua::new_with(StdLib::NONE, LuaOptions::default());
    }
    COMPILER.with(|compiler| {
        let compiler = compiler.as_ref().map_err(Clone::clone)?;
        let chunk = compiler
            .load(source)
            .set_mode(ChunkMode::Text)
            .set_name(name)
            .into_function()?;
        let mut bytes = Vec::new();
        let output = (&raw mut bytes).cast();
        unsafe {
            compiler.exec_raw::<()>(chunk, |state| {
                ffi::lua_dump(state, append_chunk, output, kind);
                ffi::lua_settop(state, 0);
            })?;
        }
        Ok(bytes)
    })
}

pub(super) fn compile(source: &[u8], name: &str) -> Result<Box<[u8]>> {
    dump(source, name, 0).map(Vec::into_boxed_slice)
}

pub(super) struct StaticChunk {
    words: Box<[u32]>,
    size: usize,
}

impl StaticChunk {
    pub(super) fn compile(source: &[u8], name: &str) -> Result<Self> {
        let mut bytes = dump(source, name, DUMP_STATIC)?;
        let size = bytes.len();
        bytes.resize(size.next_multiple_of(4), 0);
        let words = bytes.as_chunks::<4>().0;
        Ok(Self {
            words: words.iter().copied().map(u32::from_ne_bytes).collect(),
            size,
        })
    }

    pub(super) fn load(&'static self, lua: &Lua, name: &str) -> Result<Function> {
        let name = CString::new(name).map_err(Error::external)?;
        unsafe {
            lua.exec_raw((), |state| {
                let chunk = self.words.as_ptr().cast();
                if lua_loadstatic(state, chunk, self.size, name.as_ptr()) != ffi::LUA_OK {
                    ffi::lua_error(state);
                }
            })
        }
    }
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
            chunk: OnceLock::new(),
        }
    }

    pub(super) fn load(&'static self, lua: &Lua) -> Result<Function> {
        let chunk = self.chunk.get_or_init(|| {
            NAMES
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_or_insert_default()
                .insert(self.name);
            StaticChunk::compile(self.source.as_bytes(), &format!("={}", self.name))
        });
        chunk.as_ref().map_err(Clone::clone)?.load(lua, self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::{LuaString, Table};

    #[test]
    fn static_chunks_match_normal_functions_in_every_vm() -> Result<()> {
        static CHUNK: OnceLock<StaticChunk> = OnceLock::new();
        let source = b"local up = 5\nlocal function add(a)\n  local b = a + up\n  return b\nend\nreturn add\n";
        let name = "@probe.lua";
        CHUNK.get_or_init(|| StaticChunk::compile(source, name).unwrap());
        let dump = |lua: &Lua, function: &Function| -> Result<LuaString> {
            let strings: Table = lua.globals().raw_get("string")?;
            strings.raw_get::<Function>("dump")?.call(function)
        };
        for _ in 0..3 {
            let lua = Lua::new();
            let shared = CHUNK.get().unwrap().load(&lua, name)?;
            let normal = lua.load(&source[..]).set_name(name).into_function()?;
            assert_eq!(dump(&lua, &shared)?, dump(&lua, &normal)?);
            let add: Function = shared.call(())?;
            assert_eq!(add.call::<i64>(2)?, 7);
            let error = add.call::<i64>("x").unwrap_err().to_string();
            assert!(error.contains("probe.lua:3:"), "{error}");
            drop((shared, normal, add));
            lua.gc_collect()?;
        }
        Ok(())
    }
}
