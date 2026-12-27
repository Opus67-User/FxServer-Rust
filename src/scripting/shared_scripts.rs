use std::{cell::RefCell, collections::HashMap};

use mlua::{Function, Lua};

const CAPACITY: usize = 32 * 1024 * 1024;

thread_local! {
    static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Cache {
    scripts: HashMap<String, Script>,
    bytes: usize,
}

struct Script {
    source: Box<[u8]>,
    bytecode: Option<Box<[u8]>>,
}

pub(super) struct Session(());

impl Session {
    pub(super) fn start() -> Self {
        CACHE.set(Some(Cache::default()));
        Self(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        CACHE.set(None);
    }
}

pub(super) fn load(lua: &Lua, name: &str, source: &[u8]) -> Option<Function> {
    CACHE.with_borrow_mut(|cache| {
        let cache = cache.as_mut()?;
        if let Some(script) = cache.scripts.get_mut(name)
            && *script.source == *source
        {
            if script.bytecode.is_none() {
                let bytecode = super::builtin::compile(source, name).ok()?;
                cache.bytes += bytecode.len();
                script.bytecode = Some(bytecode);
            }
            return super::builtin::load_bytecode(lua, script.bytecode.as_deref()?, name).ok();
        }
        if cache.bytes + source.len() <= CAPACITY {
            cache.bytes += source.len();
            cache.scripts.insert(
                name.to_owned(),
                Script {
                    source: source.into(),
                    bytecode: None,
                },
            );
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_scripts_keep_their_debug_information_and_follow_changes() -> mlua::Result<()> {
        let session = Session::start();
        let name = "@@library/init.lua";
        let source = b"local up = 5\n\nfunction get(a)\n  local b = a + up\n  return b\nend\n";
        let describe = |lua: &Lua| -> mlua::Result<String> {
            let strings: mlua::Table = lua.globals().raw_get("string")?;
            let dump: Function = strings.raw_get("dump")?;
            let bytes: mlua::LuaString = dump.call(lua.globals().raw_get::<Function>("get")?)?;
            Ok(format!("{:?}", bytes.as_bytes().to_vec()))
        };
        let mut dumps = Vec::new();
        for attempt in 0..3 {
            let lua = Lua::new();
            let cached = load(&lua, name, source);
            assert_eq!(cached.is_some(), attempt > 0);
            let function = match cached {
                Some(function) => function,
                None => lua.load(&source[..]).set_name(name).into_function()?,
            };
            function.call::<()>(())?;
            let get: Function = lua.globals().raw_get("get")?;
            assert_eq!(get.call::<i64>(2)?, 7);
            let error = get.call::<i64>(()).unwrap_err().to_string();
            assert!(error.contains("@library/init.lua:4:"), "{error}");
            dumps.push(describe(&lua)?);
        }
        assert!(dumps.windows(2).all(|pair| pair[0] == pair[1]));
        let lua = Lua::new();
        assert!(load(&lua, name, b"changed = 1").is_none());
        assert!(load(&lua, name, b"changed = ").is_none());
        assert!(load(&lua, name, b"changed = ").is_none());
        drop(session);
        assert!(load(&lua, name, source).is_none());
        assert!(load(&lua, name, source).is_none());
        Ok(())
    }
}
