use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use mlua::{Function, Lua};

const CAPACITY: usize = 32 * 1024 * 1024;
const COMPILERS: usize = 3;

thread_local! {
    static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Cache {
    scripts: HashMap<String, Script>,
    bytes: usize,
    ahead: Arc<Ahead>,
}

#[derive(Default)]
struct Ahead {
    compiled: Mutex<Compiled>,
    finished: AtomicBool,
}

#[derive(Default)]
struct Compiled {
    scripts: HashMap<String, Option<Script>>,
    bytes: usize,
}

pub(super) struct Upcoming {
    pub(super) name: String,
    pub(super) root: PathBuf,
    pub(super) scripts: Vec<String>,
}

struct Script {
    source: Box<[u8]>,
    bytecode: Option<Box<[u8]>>,
}

impl Script {
    fn bytes(&self) -> usize {
        self.source.len() + self.bytecode.as_ref().map_or(0, |bytecode| bytecode.len())
    }
}

impl Ahead {
    fn lock(&self) -> MutexGuard<'_, Compiled> {
        self.compiled.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self, name: &str) -> Option<Script> {
        let mut compiled = self.lock();
        let script = compiled.scripts.insert(name.to_owned(), None).flatten()?;
        compiled.bytes -= script.bytes();
        Some(script)
    }

    fn compile(&self, resource: &Upcoming) {
        for script in &resource.scripts {
            for path in super::manifest::script_paths(&resource.root, script).unwrap_or_default() {
                let name = format!("@{}", local_reference(&resource.name, &path));
                let skipped = {
                    let compiled = self.lock();
                    compiled.bytes > CAPACITY || compiled.scripts.contains_key(&name)
                };
                if self.finished.load(Ordering::Relaxed) {
                    return;
                }
                if skipped || !name.contains(".lua") {
                    continue;
                }
                let Ok(source) = super::read_script(&resource.root, &resource.root.join(&path))
                else {
                    continue;
                };
                let Ok(bytecode) = super::builtin::compile(&source, &name) else {
                    continue;
                };
                let script = Script {
                    source: source.into(),
                    bytecode: Some(bytecode),
                };
                let mut compiled = self.lock();
                if !compiled.scripts.contains_key(&name) {
                    compiled.bytes += script.bytes();
                    compiled.scripts.insert(name, Some(script));
                }
            }
        }
    }
}

pub(super) fn local_reference(resource: &str, path: &std::path::Path) -> String {
    format!("@{resource}/{}", path.to_string_lossy().replace('\\', "/"))
}

pub(super) fn compile_ahead(resources: Vec<Upcoming>) {
    let Some(ahead) = CACHE.with_borrow(|cache| Some(cache.as_ref()?.ahead.clone())) else {
        return;
    };
    let threads = thread::available_parallelism()
        .map_or(0, |count| count.get() - 1)
        .min(COMPILERS)
        .min(resources.len());
    let resources = Arc::new(Mutex::new(resources.into_iter()));
    for _ in 0..threads {
        let (ahead, resources) = (ahead.clone(), resources.clone());
        let _ = thread::Builder::new()
            .name("script-compiler".into())
            .spawn(move || {
                let next = || resources.lock().unwrap_or_else(|e| e.into_inner()).next();
                while !ahead.finished.load(Ordering::Relaxed)
                    && let Some(resource) = next()
                {
                    ahead.compile(&resource);
                }
            });
    }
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
        if let Some(cache) = CACHE.take() {
            cache.ahead.finished.store(true, Ordering::Relaxed);
        }
    }
}

pub(super) fn load(lua: &Lua, name: &str, source: &[u8]) -> Option<Function> {
    CACHE.with_borrow_mut(|cache| {
        let cache = cache.as_mut()?;
        if let Some(script) = cache.ahead.take(name)
            && *script.source == *source
        {
            return super::builtin::load_bytecode(lua, script.bytecode.as_deref()?, name).ok();
        }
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

    #[test]
    fn scripts_compiled_ahead_are_used_only_for_the_same_source() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let source = b"answer = 42\n";
        std::fs::write(directory.path().join("main.lua"), source)?;
        let resource = Upcoming {
            name: "probe".into(),
            root: directory.path().canonicalize()?,
            scripts: vec!["*.lua".into()],
        };
        for (current, expected) in [(source.as_slice(), true), (b"answer = 43\n", false)] {
            let session = Session::start();
            let ahead = CACHE.with_borrow(|cache| cache.as_ref().unwrap().ahead.clone());
            ahead.compile(&resource);
            let lua = Lua::new();
            let function = load(&lua, "@@probe/main.lua", current);
            assert_eq!(function.is_some(), expected);
            assert_eq!(ahead.lock().bytes, 0);
            if let Some(function) = function {
                function.call::<()>(())?;
                assert_eq!(lua.globals().raw_get::<i64>("answer")?, 42);
            }
            drop(session);
        }
        Ok(())
    }
}
