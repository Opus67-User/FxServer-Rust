mod journal;

use std::{
    cell::{Ref, RefCell},
    collections::{BTreeSet, HashMap, hash_map::RandomState},
    fs,
    hash::BuildHasher,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use mlua::{Function, Lua, LuaString, Table, Value, ffi};
use rusqlite::{Connection, params, types::ValueRef};

use super::arguments::{c_string, scalar_argument, string_argument};
use crate::config::{SharedStartupState, StartupState};

use journal::Journal;

unsafe extern "C-unwind" {
    fn fxserver_new_string_getter(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

const UPSERT: &str = "INSERT INTO kvp (key, value) VALUES (?1, ?2)
    ON CONFLICT(key) DO UPDATE SET value = excluded.value";
const DELETE: &str = "DELETE FROM kvp WHERE key = ?1";

struct Database {
    sql: Connection,
    journal: RefCell<Journal>,
}

impl Drop for Database {
    fn drop(&mut self) {
        if let Err(error) = self.journal.get_mut().checkpoint(&self.sql) {
            eprintln!("Could not checkpoint KVP on shutdown: {error:#}");
        }
    }
}

const MAX_CACHED_KEYS: usize = 1024;
const MAX_CACHED_KEY_BYTES: usize = 1024;
const MAX_CACHED_VALUE_BYTES: usize = 4096;
const MAX_CACHED_SCAN_KEYS: usize = 128;
const MAX_CACHED_SCAN_BYTES: usize = 64 * 1024;
const KEY_FILTER_WORDS: usize = 4096;
const KEY_FILTER_SEED_LIMIT: usize = 32 * 1024;

struct KeyFilter {
    hasher: RandomState,
    words: Box<[u64]>,
    empty: bool,
}

impl KeyFilter {
    fn load(connection: &Connection) -> rusqlite::Result<Option<Self>> {
        if connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = 'kvp' COLLATE NOCASE
            )",
            [],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        let mut filter = Self {
            hasher: RandomState::new(),
            words: vec![0; KEY_FILTER_WORDS].into_boxed_slice(),
            empty: true,
        };
        let mut select = connection.prepare("SELECT key FROM kvp")?;
        let mut rows = select.query([])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            if count == KEY_FILTER_SEED_LIMIT {
                return Ok(None);
            }
            if let ValueRef::Blob(key) = row.get_ref(0)? {
                filter.insert(key);
            }
            count += 1;
        }
        Ok(Some(filter))
    }

    fn slot(&self, key: &[u8]) -> (usize, u64) {
        let hash = self.hasher.hash_one(key);
        let mask =
            (1 << ((hash >> 12) & 63)) | (1 << ((hash >> 18) & 63)) | (1 << ((hash >> 24) & 63));
        (hash as usize % KEY_FILTER_WORDS, mask)
    }

    fn insert(&mut self, key: &[u8]) {
        let (index, mask) = self.slot(key);
        self.words[index] |= mask;
        self.empty = false;
    }

    fn may_contain(&self, key: &[u8]) -> bool {
        if self.empty {
            return false;
        }
        let (index, mask) = self.slot(key);
        self.words[index] & mask == mask
    }
}

#[derive(Default)]
struct ReadCache {
    values: HashMap<Vec<u8>, Vec<u8>>,
    key: Vec<u8>,
}

impl ReadCache {
    fn insert(&mut self, value: &[u8]) {
        if self.key.len() <= MAX_CACHED_KEY_BYTES && value.len() <= MAX_CACHED_VALUE_BYTES {
            if self.values.len() == MAX_CACHED_KEYS {
                self.values.clear();
            }
            self.values.insert(self.key.clone(), value.to_vec());
        }
    }
}

struct FindHandle {
    keys: Rc<[Vec<u8>]>,
    next: usize,
}

struct FindSnapshot {
    prefix: Vec<u8>,
    keys: Rc<[Vec<u8>]>,
}

pub(crate) struct KvpStore {
    server_root: PathBuf,
    state: SharedStartupState,
    connection: RefCell<Option<Database>>,
    read_cache: RefCell<ReadCache>,
    find_snapshot: RefCell<Option<FindSnapshot>>,
    handles: RefCell<Vec<Option<FindHandle>>>,
}

impl KvpStore {
    pub(crate) fn new(server_root: &Path, state: SharedStartupState) -> Self {
        Self {
            server_root: server_root.to_path_buf(),
            state,
            connection: RefCell::new(None),
            read_cache: RefCell::new(ReadCache::default()),
            find_snapshot: RefCell::new(None),
            handles: RefCell::new((0..64).map(|_| None).collect()),
        }
    }

    fn open_connection(&self) -> Result<Database> {
        let root = self.server_root.canonicalize().with_context(|| {
            format!("cannot resolve server root {}", self.server_root.display())
        })?;
        let database_name = {
            let mut state = StartupState::write(&self.state);
            match state.convar(b"sv_kvsname") {
                Some(value) => std::str::from_utf8(value)
                    .context("sv_kvsName must be UTF-8")?
                    .to_owned(),
                None => {
                    state.set_convar(b"sv_kvsName", b"default");
                    String::from("default")
                }
            }
        };
        let mut components = Path::new(&database_name).components();
        ensure!(
            matches!(components.next(), Some(std::path::Component::Normal(_)))
                && components.next().is_none(),
            "sv_kvsName must be one path component"
        );
        let database_parent = root.join("db");
        fs::create_dir_all(&database_parent).with_context(|| {
            format!("cannot create KVP directory {}", database_parent.display())
        })?;
        let database_parent = database_parent.canonicalize().with_context(|| {
            format!("cannot resolve KVP directory {}", database_parent.display())
        })?;
        ensure!(
            database_parent.starts_with(&root),
            "KVP directory is outside the server root"
        );
        let database_root = database_parent.join(database_name);
        fs::create_dir_all(&database_root)
            .with_context(|| format!("cannot create KVP directory {}", database_root.display()))?;
        let resolved_root = database_root
            .canonicalize()
            .with_context(|| format!("cannot resolve KVP directory {}", database_root.display()))?;
        ensure!(
            resolved_root.starts_with(&root),
            "KVP directory is outside the server root"
        );
        let database_file = resolved_root.join("kvp.sqlite3");
        let journal_path = resolved_root.join("kvp.redo-v1");
        for file in [
            journal_path.clone(),
            database_file.clone(),
            resolved_root.join("kvp.sqlite3-wal"),
            resolved_root.join("kvp.sqlite3-shm"),
        ] {
            match fs::symlink_metadata(&file) {
                Ok(_) => {
                    let resolved_file = file.canonicalize().with_context(|| {
                        format!("cannot resolve KVP database file {}", file.display())
                    })?;
                    ensure!(
                        resolved_file.starts_with(&resolved_root) && resolved_file.is_file(),
                        "KVP database file is outside its directory"
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!("cannot inspect KVP database file {}", file.display())
                    });
                }
            }
        }
        let connection =
            Connection::open(database_file).context("cannot open resource KVP database")?;
        connection
            .execute_batch(
                "PRAGMA locking_mode = EXCLUSIVE;
                 PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = FULL;
                 BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS kvp (
                     key BLOB PRIMARY KEY NOT NULL,
                     value BLOB NOT NULL
                 ) WITHOUT ROWID;
                 COMMIT;",
            )
            .context("cannot initialize resource KVP database")?;
        let mut journal = Journal::open(&journal_path).context("cannot open KVP journal")?;
        journal
            .checkpoint(&connection)
            .context("cannot recover resource KVP journal")?;
        journal.initialize_key_filter(&connection);
        Ok(Database {
            sql: connection,
            journal: RefCell::new(journal),
        })
    }

    fn connection(&self) -> Result<Ref<'_, Database>> {
        if self.connection.borrow().is_none() {
            *self.connection.borrow_mut() = Some(self.open_connection()?);
        }
        let connection = Ref::map(self.connection.borrow(), |connection| {
            connection.as_ref().expect("KVP database initialized")
        });
        Ok(connection)
    }

    fn full_key(resource: &str, key: &[u8]) -> Vec<u8> {
        let key = c_string(key);
        let mut full_key = Vec::with_capacity(5 + resource.len() + key.len());
        Self::write_key(&mut full_key, resource, key);
        full_key
    }

    fn write_key(destination: &mut Vec<u8>, resource: &str, key: &[u8]) {
        destination.clear();
        destination.extend_from_slice(b"res:");
        destination.extend_from_slice(resource.as_bytes());
        destination.push(b':');
        destination.extend_from_slice(key);
    }

    fn put(&self, resource: &str, key: &[u8], value: &[u8], sync: bool) -> Result<()> {
        self.mutate(resource, key, Some(value), sync)
            .context("could not write resource KVP")
    }

    fn put_int(&self, resource: &str, key: &[u8], value: i32, sync: bool) -> Result<()> {
        let mut buffer = std::io::Cursor::new([0; 5]);
        rmp_serde::encode::write(&mut buffer, &value)?;
        self.put(
            resource,
            key,
            &buffer.get_ref()[..buffer.position() as usize],
            sync,
        )
    }

    fn mutate(&self, resource: &str, key: &[u8], value: Option<&[u8]>, sync: bool) -> Result<()> {
        let mut cache = self.read_cache.borrow_mut();
        let ReadCache {
            key: full_key,
            values,
        } = &mut *cache;
        let mut large_key = Vec::new();
        let full_key = if key.len() > MAX_CACHED_KEY_BYTES {
            &mut large_key
        } else {
            full_key
        };
        Self::write_key(full_key, resource, c_string(key));
        let db = self.connection()?;
        let mut journal = db.journal.borrow_mut();
        if sync || !journal.record(&db.sql, full_key, value)? {
            journal.checkpoint(&db.sql)?;
            if let Some(value) = value {
                db.sql
                    .prepare_cached(UPSERT)?
                    .execute(params![&*full_key, value])?;
                journal.note_sql_write(full_key);
            } else {
                db.sql.prepare_cached(DELETE)?.execute([&*full_key])?;
            }
        }
        values.remove(full_key);
        self.invalidate_snapshot(full_key);
        Ok(())
    }

    fn get<T>(
        &self,
        resource: &str,
        key: &[u8],
        decode: impl FnOnce(&[u8]) -> mlua::Result<T>,
    ) -> mlua::Result<Option<T>> {
        let mut cache = self.read_cache.borrow_mut();
        let key = if key.len() <= MAX_CACHED_KEY_BYTES {
            Self::write_key(&mut cache.key, resource, c_string(key));
            if let Some(value) = cache.values.get(&cache.key) {
                return decode(value).map(Some);
            }
            None
        } else {
            Some(Self::full_key(resource, key))
        };
        let sql_error = |error| {
            mlua::Error::external(anyhow::Error::new(error).context("could not read resource KVP"))
        };
        let connection = self.connection().map_err(mlua::Error::external)?;
        let full_key = key.as_ref().unwrap_or(&cache.key);
        let journal = connection.journal.borrow();
        if let Some(latest) = journal.latest(full_key) {
            return latest.map(decode).transpose();
        }
        if let Some(pending) = journal.pending.get(full_key) {
            if let Some(value) = pending {
                if key.is_none() {
                    cache.insert(value);
                }
                return decode(value).map(Some);
            }
            return Ok(None);
        }
        if !journal.may_contain_sql_key(full_key) {
            return Ok(None);
        }
        let mut read = connection
            .sql
            .prepare_cached("SELECT value FROM kvp WHERE key = ?1")
            .map_err(sql_error)?;
        let mut rows = read
            .query(params![key.as_ref().unwrap_or(&cache.key)])
            .map_err(sql_error)?;
        let Some(row) = rows.next().map_err(sql_error)? else {
            return Ok(None);
        };
        match row.get_ref(0).map_err(sql_error)? {
            ValueRef::Blob(value) => {
                if key.is_none() {
                    cache.insert(value);
                }
                decode(value).map(Some)
            }
            value => Err(sql_error(rusqlite::Error::InvalidColumnType(
                0,
                "value".to_owned(),
                value.data_type(),
            ))),
        }
    }

    fn delete(&self, resource: &str, key: &[u8], sync: bool) -> Result<()> {
        self.mutate(resource, key, None, sync)
            .context("could not delete resource KVP")
    }

    fn invalidate_snapshot(&self, key: &[u8]) {
        let mut snapshot = self.find_snapshot.borrow_mut();
        if snapshot
            .as_ref()
            .is_some_and(|entry| key.starts_with(&entry.prefix))
        {
            *snapshot = None;
        }
    }

    fn start_find(&self, resource: &str, prefix: &[u8]) -> Result<i32> {
        let full_prefix = Self::full_key(resource, prefix);
        let mut snapshot = self.find_snapshot.borrow_mut();
        let keys = match snapshot.as_ref() {
            Some(entry) if entry.prefix == full_prefix => Rc::clone(&entry.keys),
            _ => {
                let keys = self.collect_keys(&full_prefix)?;
                if keys.len() <= MAX_CACHED_SCAN_KEYS
                    && full_prefix.len() <= MAX_CACHED_KEY_BYTES
                    && keys.iter().map(Vec::len).sum::<usize>() <= MAX_CACHED_SCAN_BYTES
                {
                    *snapshot = Some(FindSnapshot {
                        prefix: full_prefix,
                        keys: Rc::clone(&keys),
                    });
                }
                keys
            }
        };
        let mut handles = self.handles.borrow_mut();
        let Some(index) = handles.iter().position(Option::is_none) else {
            return Ok(-1);
        };
        handles[index] = Some(FindHandle { keys, next: 0 });
        Ok(index as i32)
    }

    fn collect_keys(&self, prefix: &[u8]) -> Result<Rc<[Vec<u8>]>> {
        let connection = self.connection()?;
        let mut statement = connection
            .sql
            .prepare_cached("SELECT key FROM kvp WHERE key >= ?1 ORDER BY key")?;
        let rows = statement.query_map(params![prefix], |row| row.get::<_, Vec<u8>>(0))?;
        let mut keys = Vec::new();
        for row in rows {
            let key = row?;
            if !key.starts_with(prefix) {
                break;
            }
            keys.push(key);
        }
        let journal = connection.journal.borrow();
        let mut changes = journal
            .pending
            .range::<[u8], _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(key, _)| key.starts_with(prefix))
            .peekable();
        if changes.peek().is_some() {
            let mut merged: BTreeSet<_> = keys.into_iter().collect();
            for (key, value) in changes {
                if value.is_some() {
                    merged.insert(key.clone());
                } else {
                    merged.remove(key);
                }
            }
            keys = merged.into_iter().collect();
        }
        Ok(keys.into())
    }

    fn find(
        &self,
        lua: &Lua,
        index: i32,
        caller_resource: &str,
    ) -> mlua::Result<Option<LuaString>> {
        let mut handles = self.handles.borrow_mut();
        let Some(handle) = handles.get_mut(index as usize).and_then(Option::as_mut) else {
            return Ok(None);
        };
        let Some(key) = handle.keys.get(handle.next) else {
            return Ok(None);
        };
        handle.next += 1;
        let key_offset = 5 + caller_resource.len();
        lua.create_string(&key[key_offset.min(key.len())..])
            .map(Some)
    }

    fn end_find(&self, index: i32) {
        if let Some(handle) = self.handles.borrow_mut().get_mut(index as usize) {
            *handle = None;
        }
    }

    fn flush(&self) -> Result<()> {
        self.connection()?.journal.borrow().flush()
    }
}

fn pack_string(value: &[u8]) -> Vec<u8> {
    let length = value.len();
    let mut encoded = Vec::with_capacity(length + 5);
    if length <= 31 {
        encoded.push(0xa0 | length as u8);
    } else if length <= u8::MAX as usize {
        encoded.extend_from_slice(&[0xd9, length as u8]);
    } else if length <= u16::MAX as usize {
        encoded.push(0xda);
        encoded.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        encoded.push(0xdb);
        encoded.extend_from_slice(&(length as u32).to_be_bytes());
    }
    encoded.extend_from_slice(value);
    encoded
}

fn unpack_string(value: &[u8]) -> mlua::Result<&[u8]> {
    let Some((&marker, rest)) = value.split_first() else {
        return Err(mlua::Error::runtime(
            "resource KVP value is not a MessagePack string",
        ));
    };
    let (header, length) = match marker {
        0xa0..=0xbf => (0, usize::from(marker & 0x1f)),
        0xd9 => (
            1,
            usize::from(
                *rest
                    .first()
                    .ok_or_else(|| mlua::Error::runtime("invalid MessagePack string"))?,
            ),
        ),
        0xda => {
            let bytes: [u8; 2] = rest
                .get(..2)
                .ok_or_else(|| mlua::Error::runtime("invalid MessagePack string"))?
                .try_into()
                .expect("two bytes");
            (2, usize::from(u16::from_be_bytes(bytes)))
        }
        0xdb => {
            let bytes: [u8; 4] = rest
                .get(..4)
                .ok_or_else(|| mlua::Error::runtime("invalid MessagePack string"))?
                .try_into()
                .expect("four bytes");
            (4, u32::from_be_bytes(bytes) as usize)
        }
        _ => {
            return Err(mlua::Error::runtime(
                "resource KVP value is not a MessagePack string",
            ));
        }
    };
    let payload = rest
        .get(header..)
        .ok_or_else(|| mlua::Error::runtime("invalid MessagePack string"))?;
    payload
        .get(..length)
        .ok_or_else(|| mlua::Error::runtime("invalid MessagePack string"))
}

fn decode_native_float(value: &[u8]) -> mlua::Result<f32> {
    let value = rmp_serde::from_slice::<f32>(value)
        .or_else(|_| rmp_serde::from_slice::<i64>(value).map(|value| value as f32))
        .or_else(|_| rmp_serde::from_slice::<u64>(value).map(|value| value as f32))
        .map_err(|_| mlua::Error::runtime("native 0000000035bdceea: bad cast"))?;
    Ok(normalize_float(value))
}

fn decode_native_int(value: &[u8]) -> mlua::Result<i32> {
    if let Ok(value) = rmp_serde::from_slice::<i32>(value) {
        return Ok(value);
    }
    let value = rmp_serde::from_slice::<f32>(value)
        .map_err(|_| mlua::Error::runtime("native 00000000557b586a: bad cast"))?;
    if !value.is_finite()
        || value.fract() != 0.0
        || value < i32::MIN as f32
        || value >= 2_147_483_648.0_f32
    {
        return Err(mlua::Error::runtime("native 00000000557b586a: bad cast"));
    }
    Ok(value as i32)
}

fn normalize_float(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

fn pack_native_float(value: f32) -> Result<Vec<u8>> {
    let value = normalize_float(value);
    let wide = f64::from(value);
    if value.fract() == 0.0 && (0.0..18_446_744_073_709_551_616.0).contains(&wide) {
        return rmp_serde::to_vec(&(value as u64)).context("could not encode resource KVP float");
    }
    if value.fract() == 0.0 && (-9_223_372_036_854_775_808.0..0.0).contains(&wide) {
        return rmp_serde::to_vec(&(value as i64)).context("could not encode resource KVP float");
    }
    rmp_serde::to_vec(&value).context("could not encode resource KVP float")
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    store: Rc<KvpStore>,
) -> mlua::Result<()> {
    let set_string_store = Rc::clone(&store);
    let set_string_resource = resource.to_owned();
    let set_string = lua.create_function(move |_, (key, value): (LuaString, LuaString)| {
        set_string_store
            .put(
                &set_string_resource,
                &key.as_bytes(),
                &pack_string(c_string(&value.as_bytes())),
                true,
            )
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let set_string_no_store = Rc::clone(&store);
    let set_string_no_resource = resource.to_owned();
    let set_string_no_sync =
        lua.create_function(move |_, (key, value): (LuaString, LuaString)| {
            set_string_no_store
                .put(
                    &set_string_no_resource,
                    &key.as_bytes(),
                    &pack_string(c_string(&value.as_bytes())),
                    false,
                )
                .map_err(mlua::Error::external)?;
            Ok(Value::Boolean(false))
        })?;
    let set_int_store = Rc::clone(&store);
    let set_int_resource = resource.to_owned();
    let set_int = lua.create_function(move |_, (key, value): (LuaString, i32)| {
        set_int_store
            .put_int(&set_int_resource, &key.as_bytes(), value, true)
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let set_int_no_store = Rc::clone(&store);
    let set_int_no_resource = resource.to_owned();
    let set_int_no_sync = lua.create_function(move |_, (key, value): (LuaString, i32)| {
        set_int_no_store
            .put_int(&set_int_no_resource, &key.as_bytes(), value, false)
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let set_float_store = Rc::clone(&store);
    let set_float_resource = resource.to_owned();
    let set_float = lua.create_function(move |_, (key, value): (LuaString, i32)| {
        let value = normalize_float(f32::from_bits(value as u32));
        set_float_store
            .put(
                &set_float_resource,
                &key.as_bytes(),
                &pack_native_float(value).map_err(mlua::Error::external)?,
                true,
            )
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let set_float_no_store = Rc::clone(&store);
    let set_float_no_resource = resource.to_owned();
    let set_float_no_sync = lua.create_function(move |_, (key, value): (LuaString, i32)| {
        let value = normalize_float(f32::from_bits(value as u32));
        set_float_no_store
            .put(
                &set_float_no_resource,
                &key.as_bytes(),
                &pack_native_float(value).map_err(mlua::Error::external)?,
                false,
            )
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;

    let get_string_store = Rc::clone(&store);
    let get_string_resource = resource.to_owned();
    let get_string = lua.create_function(move |lua, key: LuaString| {
        get_string_store.get(&get_string_resource, &key.as_bytes(), |value| {
            unpack_string(value)
                .map_err(|_| mlua::Error::runtime("native 000000005240da5a: bad cast"))
                .and_then(|value| lua.create_string(value))
        })
    })?;
    let get_int_store = Rc::clone(&store);
    let get_int_resource = resource.to_owned();
    let get_int = lua.create_function(move |_, key: LuaString| {
        Ok(get_int_store
            .get(&get_int_resource, &key.as_bytes(), decode_native_int)?
            .unwrap_or_default())
    })?;
    let get_float_store = Rc::clone(&store);
    let get_float_resource = resource.to_owned();
    let get_float = lua.create_function(move |_, key: LuaString| {
        Ok(get_float_store
            .get(&get_float_resource, &key.as_bytes(), decode_native_float)?
            .unwrap_or_default())
    })?;
    let delete_store = Rc::clone(&store);
    let delete_resource = resource.to_owned();
    let delete = lua.create_function(move |_, key: LuaString| {
        delete_store
            .delete(&delete_resource, &key.as_bytes(), true)
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let delete_no_store = Rc::clone(&store);
    let delete_no_resource = resource.to_owned();
    let delete_no_sync = lua.create_function(move |_, key: LuaString| {
        delete_no_store
            .delete(&delete_no_resource, &key.as_bytes(), false)
            .map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;
    let start_find_store = Rc::clone(&store);
    let start_find_resource = resource.to_owned();
    let start_find = lua.create_function(move |_, prefix: LuaString| {
        start_find_store
            .start_find(&start_find_resource, &prefix.as_bytes())
            .map_err(mlua::Error::external)
    })?;
    let find_store = Rc::clone(&store);
    let find_resource = resource.to_owned();
    let find =
        lua.create_function(move |lua, index: i32| find_store.find(lua, index, &find_resource))?;
    let end_find_store = Rc::clone(&store);
    let end_find = lua.create_function(move |_, index: i32| {
        end_find_store.end_find(index);
        Ok(Value::Boolean(false))
    })?;
    let flush_store = Rc::clone(&store);
    let flush = lua.create_function(move |_, ()| {
        flush_store.flush().map_err(mlua::Error::external)?;
        Ok(Value::Boolean(false))
    })?;

    let bindings = lua.create_table_from([
        ("set_string", set_string),
        ("set_string_no_sync", set_string_no_sync),
        ("set_int", set_int),
        ("set_int_no_sync", set_int_no_sync),
        ("set_float", set_float),
        ("set_float_no_sync", set_float_no_sync),
        ("get_string", get_string),
        ("get_int", get_int),
        ("get_float", get_float),
        ("delete", delete),
        ("delete_no_sync", delete_no_sync),
        ("start_find", start_find),
        ("find", find),
        ("end_find", end_find),
        ("flush", flush),
        ("native_string", string_argument(lua)?),
        ("native_set_int", scalar_argument(lua, 0x06a2_b1e8)?),
        ("native_set_int_no_sync", scalar_argument(lua, 0x26ae_b707)?),
        ("native_set_float", scalar_argument(lua, 0x9add_2938)?),
        (
            "native_set_float_no_sync",
            scalar_argument(lua, 0x3517_bfbe)?,
        ),
        ("native_find_int", scalar_argument(lua, 0xbd7b_ebc5)?),
        ("native_end_find_int", scalar_argument(lua, 0xb321_0203)?),
        ("make_string_getter", unsafe {
            lua.create_c_function(fxserver_new_string_getter)?
        }),
    ])?;
    let (set_string, set_string_no_sync, set_int, set_int_no_sync, set_float, set_float_no_sync, get_string, get_int, get_float, delete, delete_no_sync, start_find, find, end_find, flush) = lua.load(
        r#"
local bindings = ...
local set_string, set_string_no_sync, set_int, set_int_no_sync, set_float, set_float_no_sync, get_string, get_int, get_float, delete, delete_no_sync, start_find, find, end_find, flush = bindings.set_string, bindings.set_string_no_sync, bindings.set_int, bindings.set_int_no_sync, bindings.set_float, bindings.set_float_no_sync, bindings.get_string, bindings.get_int, bindings.get_float, bindings.delete, bindings.delete_no_sync, bindings.start_find, bindings.find, bindings.end_find, bindings.flush
local native_string = bindings.native_string
local make_string_getter = bindings.make_string_getter
local fail = error
local function wrap(fn, hash, second, required_second)
    local null_name = "native " .. hash .. ": Argument at index 0 was null."
    return function(a, b)
        a = native_string(a)
        if a == nil then fail(null_name, 0) end
        if second then
            b = second(b)
            if required_second and b == nil then
                fail("native " .. hash .. ": Argument at index 1 was null.", 0)
            end
        end
        return fn(a, b)
    end
end
return wrap(set_string, "0000000021c7a35b", native_string, true),
    wrap(set_string_no_sync, "000000000cf9a2ff", native_string, true),
    wrap(set_int, "0000000006a2b1e8", bindings.native_set_int),
    wrap(set_int_no_sync, "0000000026aeb707", bindings.native_set_int_no_sync),
    wrap(set_float, "000000009add2938", bindings.native_set_float),
    wrap(set_float_no_sync, "000000003517bfbe", bindings.native_set_float_no_sync),
    make_string_getter(wrap(get_string, "000000005240da5a"), get_string),
    make_string_getter(wrap(get_int, "00000000557b586a"), get_int),
    make_string_getter(wrap(get_float, "0000000035bdceea"), get_float),
    wrap(delete, "000000007389b5df"),
    wrap(delete_no_sync, "0000000004152c90"),
    wrap(start_find, "00000000dd379006"),
    function(index) return find(bindings.native_find_int(index)) end,
    function(index) return end_find(bindings.native_end_find_int(index)) end,
    flush
"#).set_name("Resource KVP natives").call::<(Function, Function, Function, Function, Function, Function, Function, Function, Function, Function, Function, Function, Function, Function, Function)>(
        bindings
    )?;

    globals.raw_set("SetResourceKvp", set_string)?;
    globals.raw_set("SetResourceKvpNoSync", set_string_no_sync)?;
    globals.raw_set("SetResourceKvpInt", set_int)?;
    globals.raw_set("SetResourceKvpIntNoSync", set_int_no_sync)?;
    globals.raw_set("SetResourceKvpFloat", set_float)?;
    globals.raw_set("SetResourceKvpFloatNoSync", set_float_no_sync)?;
    globals.raw_set("GetResourceKvpString", get_string)?;
    globals.raw_set("GetResourceKvpInt", get_int)?;
    globals.raw_set("GetResourceKvpFloat", get_float)?;
    globals.raw_set("DeleteResourceKvp", delete)?;
    globals.raw_set("DeleteResourceKvpNoSync", delete_no_sync)?;
    globals.raw_set("StartFindKvp", start_find)?;
    globals.raw_set("FindKvp", find)?;
    globals.raw_set("EndFindKvp", end_find)?;
    globals.raw_set("FlushResourceKvp", flush)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use anyhow::Result;

    use super::*;
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    fn test_store(root: &Path) -> Rc<KvpStore> {
        Rc::new(KvpStore::new(
            root,
            StartupState::new(&ServerConfig::default()),
        ))
    }

    #[test]
    fn persists_typed_values_and_isolates_resources() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let first = Lua::new();
        register(&first, &first.globals(), "first", Rc::clone(&store))?;
        first.load("SetResourceKvp('text', 'hi\\0there'); SetResourceKvp('binary', string.char(255)); SetResourceKvpInt('number', -17); SetResourceKvpFloat('decimal', 1.25); FlushResourceKvp()").exec()?;
        let second = Lua::new();
        register(&second, &second.globals(), "second", Rc::clone(&store))?;
        second
            .load("assert(GetResourceKvpString('text') == nil); SetResourceKvp('text', 'other')")
            .exec()?;
        first.load("assert(GetResourceKvpString('text') == 'hi'); assert(GetResourceKvpString('binary') == string.char(255)); assert(GetResourceKvpInt('number') == -17); assert(GetResourceKvpFloat('decimal') == 1.25)").exec()?;
        drop(first);
        drop(second);
        drop(store);
        let reopened = test_store(root.path());
        let lua = Lua::new();
        register(&lua, &lua.globals(), "first", reopened)?;
        lua.load("assert(GetResourceKvpString('text') == 'hi'); assert(GetResourceKvpString('binary') == string.char(255)); assert(GetResourceKvpInt('number') == -17); assert(GetResourceKvpFloat('decimal') == 1.25)").exec()?;
        assert!(root.path().join("db/default/kvp.sqlite3").exists());
        Ok(())
    }

    #[test]
    fn cached_reads_follow_committed_writes_and_deletes_across_vms() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let writer = Lua::new();
        let reader = Lua::new();
        register(&writer, &writer.globals(), "probe", Rc::clone(&store))?;
        register(&reader, &reader.globals(), "probe", Rc::clone(&store))?;

        reader
            .load(
                "assert(GetResourceKvpInt('key') == 0 and GetResourceKvpString('pending') == nil)",
            )
            .exec()?;
        writer.load("SetResourceKvpInt('key', 17)").exec()?;
        reader
            .load("assert(GetResourceKvpInt('key') == 17)")
            .exec()?;
        reader
            .load(
                r#"
local mt = getmetatable("")
mt.__tostring = function() return "key" end
assert(GetResourceKvpInt("redirected") == 17)
mt.__tostring = nil
assert(GetResourceKvpInt("redirected") == 0)
"#,
            )
            .exec()?;
        let competing = Connection::open(root.path().join("db/default/kvp.sqlite3"))?;
        competing.busy_timeout(std::time::Duration::ZERO)?;
        let error = competing
            .query_row("SELECT count(*) FROM kvp", [], |row| row.get::<_, i32>(0))
            .expect_err("a second connection must not access the owned database");
        assert_eq!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );

        writer
            .load("SetResourceKvpNoSync('pending\0suffix', 'visible'); SetResourceKvpFloatNoSync('key\0suffix', 18.0)")
            .exec()?;
        reader.load("assert(GetResourceKvpString('pending') == 'visible'); assert(GetResourceKvpFloat('key') == 18.0); assert(GetResourceKvpInt('key') == 18)").exec()?;
        writer
            .load("DeleteResourceKvpNoSync('key'); DeleteResourceKvpNoSync('pending'); FlushResourceKvp()")
            .exec()?;
        reader
            .load("assert(GetResourceKvpString('key') == nil and GetResourceKvpInt('key') == 0 and GetResourceKvpString('pending') == nil)")
            .exec()?;
        drop(writer);
        drop(reader);
        drop(store);
        let count =
            competing.query_row("SELECT count(*) FROM kvp", [], |row| row.get::<_, i32>(0))?;
        assert_eq!(count, 0);
        Ok(())
    }

    #[test]
    fn synchronous_writes_checkpoint_and_flush_keeps_the_journal_replayable() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let stored = || -> Result<Vec<u8>> {
            Ok(store.connection()?.sql.query_row(
                "SELECT value FROM kvp WHERE key = ?1",
                [b"res:probe:key"],
                |row| row.get(0),
            )?)
        };

        store.put("probe", b"key", &[1], false)?;
        assert!(!store.connection()?.journal.borrow().pending.is_empty());
        store.put("probe", b"other", &[2], true)?;
        assert!(store.connection()?.journal.borrow().pending.is_empty());
        assert_eq!(store.get("probe", b"key", decode_native_int)?, Some(1));
        store.delete("probe", b"other", false)?;
        store.flush()?;
        assert_eq!(stored()?, vec![1]);
        let journal = Journal::open(&root.path().join("db/default/kvp.redo-v1"))?;
        assert_eq!(
            journal.pending.get(b"res:probe:other".as_slice()),
            Some(&None)
        );
        Ok(())
    }

    #[test]
    fn integer_reads_follow_the_latest_frame_and_subsequent_sql_writes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        for value in [
            i32::MIN,
            -32769,
            -129,
            -33,
            -32,
            0,
            127,
            128,
            256,
            65536,
            i32::MAX,
        ] {
            store.put_int("probe", b"key", value, false)?;
            let encoded = store.get("probe", b"key", |v| Ok(v.to_vec()))?;
            assert_eq!(encoded, Some(rmp_serde::to_vec(&value)?));
        }
        store.put_int("probe", b"key", 9, true)?;
        assert_eq!(store.get("probe", b"key", decode_native_int)?, Some(9));
        store.delete("probe", b"key", false)?;
        assert_eq!(store.get("probe", b"key", decode_native_int)?, None);
        store.put_int("probe", b"key", -7, true)?;
        assert_eq!(store.get("probe", b"key", decode_native_int)?, Some(-7));
        Ok(())
    }

    #[test]
    fn recovery_replays_complete_records_and_rejects_a_bad_checksum() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("redo");
        let sql = Connection::open_in_memory()?;
        sql.execute_batch("CREATE TABLE kvp(key BLOB PRIMARY KEY, value BLOB NOT NULL)")?;
        {
            let mut journal = Journal::open(&path)?;
            journal.record(&sql, b"deleted", Some(b"first"))?;
            journal.record(&sql, b"deleted", None)?;
            journal.record(&sql, b"kept", Some(b"\xff\0"))?;
        }
        let complete = fs::read(&path)?;
        for tail in [&complete[..3], &complete[..15]] {
            fs::write(&path, [complete.as_slice(), tail].concat())?;
            let mut recovered = Journal::open(&path)?;
            assert_eq!(fs::read(&path)?, complete);
            recovered.checkpoint(&sql)?;
            assert_eq!(fs::metadata(&path)?.len(), 0);
            let value: Vec<u8> =
                sql.query_row("SELECT value FROM kvp WHERE key = ?1", [b"kept"], |row| {
                    row.get(0)
                })?;
            assert_eq!(value, b"\xff\0");
            assert_eq!(
                sql.query_row("SELECT count(*) FROM kvp", [], |row| row.get::<_, i32>(0))?,
                1
            );
        }
        let mut corrupt = complete;
        corrupt[8] ^= 1;
        fs::write(&path, &corrupt)?;
        assert!(Journal::open(&path).is_err());
        assert_eq!(fs::read(path)?, corrupt);
        Ok(())
    }

    #[test]
    fn checkpoints_bounded_batches_and_retries_a_failed_transaction() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let large = vec![0x23; 600_000];
        store.put("probe", b"a", &large, false)?;
        let db = store.connection()?;
        db.sql.execute_batch("CREATE TEMP TRIGGER refuse BEFORE INSERT ON kvp BEGIN SELECT RAISE(ABORT, 'refused'); END;")?;
        assert!(store.put("probe", b"b", &large, false).is_err());
        assert_eq!(
            store.get("probe", b"a", |v| Ok(v.len()))?,
            Some(large.len())
        );
        assert_eq!(store.get("probe", b"b", |v| Ok(v.len()))?, None);
        db.sql.execute_batch("DROP TRIGGER refuse")?;
        store.put("probe", b"b", &large, false)?;
        let oversized = vec![0x52; 1_100_000];
        store.put("probe", b"c", &oversized, false)?;
        assert!(db.journal.borrow().pending.is_empty());
        for (key, size) in [
            (b"a", large.len()),
            (b"b", large.len()),
            (b"c", oversized.len()),
        ] {
            assert_eq!(store.get("probe", key, |v| Ok(v.len()))?, Some(size));
        }
        Ok(())
    }

    #[test]
    fn prefix_snapshots_refresh_after_mutation_without_moving_open_handles() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let lua = Lua::new();
        register(&lua, &lua.globals(), "probe", store)?;
        lua.load(
            r#"
SetResourceKvpInt('pre_a', 1)
local old = StartFindKvp('pre_')
local peer = StartFindKvp('pre_')
SetResourceKvpIntNoSync('pre_b', 2)
DeleteResourceKvp('pre_a')
local updated = StartFindKvp('pre_')
assert(FindKvp(old) == 'pre_a' and FindKvp(peer) == 'pre_a')
assert(FindKvp(old) == nil and FindKvp(peer) == nil)
assert(FindKvp(updated) == 'pre_b' and FindKvp(updated) == nil)
EndFindKvp(old)
EndFindKvp(peer)
EndFindKvp(updated)
"#,
        )
        .exec()?;
        Ok(())
    }

    #[test]
    fn iterates_prefixes_and_releases_shared_slots() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let first = Lua::new();
        register(&first, &first.globals(), "first", Rc::clone(&store))?;
        first.load("SetResourceKvp('pre_b', ''); SetResourceKvp('pre_a', ''); SetResourceKvp('other', '')").exec()?;
        let second = Lua::new();
        register(&second, &second.globals(), "second", Rc::clone(&store))?;
        let same_length = Lua::new();
        register(
            &same_length,
            &same_length.globals(),
            "other",
            Rc::clone(&store),
        )?;
        let handle = first.load("return StartFindKvp('pre_')").eval::<i32>()?;
        same_length
            .load(format!("assert(FindKvp({handle}) == 'pre_a'); assert(FindKvp({handle}) == 'pre_b'); assert(FindKvp({handle}) == nil); EndFindKvp({handle})"))
            .exec()?;
        let handle = first.load("return StartFindKvp('pre_')").eval::<i32>()?;
        second
            .load(format!("local first = FindKvp({handle}); assert(first == 're_a', tostring(first)); assert(FindKvp({handle}) == 're_b'); assert(FindKvp({handle}) == nil); EndFindKvp({handle})"))
            .exec()?;
        for expected in 0..64 {
            assert_eq!(store.start_find("first", b"")?, expected);
        }
        assert_eq!(store.start_find("first", b"")?, -1);
        for index in 0..64 {
            store.end_find(index);
        }
        assert_eq!(store.start_find("first", b"")?, 0);
        Ok(())
    }

    #[test]
    fn matches_stock_default_values_and_native_return_types() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let lua = Lua::new();
        register(&lua, &lua.globals(), "probe", Rc::clone(&store))?;
        lua.load(
            "assert(select('#', GetResourceKvpString('missing')) == 1); assert(GetResourceKvpString('missing') == nil); assert(GetResourceKvpInt('missing') == 0); assert(math.type(GetResourceKvpFloat('missing')) == 'float' and GetResourceKvpFloat('missing') == 0.0)",
        )
        .exec()?;
        lua.load(
            "assert(SetResourceKvp('write', 'value') == false); assert(select('#', SetResourceKvpInt('integer', 1)) == 1); assert(SetResourceKvpFloat('float', 1.25) == false); assert(SetResourceKvpIntNoSync('integer_nosync', 2) == false); assert(SetResourceKvpFloatNoSync('float_nosync', 2.5) == false); assert(DeleteResourceKvp('missing') == false); assert(DeleteResourceKvpNoSync('missing') == false); assert(FlushResourceKvp() == false); assert(EndFindKvp(-1) == false); assert(FindKvp(-1) == nil)",
        )
        .exec()?;
        lua.load("assert(GetResourceKvpFloat('integer') == 1.0); assert(math.type(GetResourceKvpFloat('integer')) == 'float')")
            .exec()?;
        lua.load("SetResourceKvpFloat('integer_float', 1); SetResourceKvpFloat('whole_float', 1.0); SetResourceKvpInt('float_integer', 1.0); SetResourceKvpFloat('negative_zero', -0.0); assert(GetResourceKvpFloat('integer_float') == math.ldexp(1.0, -149)); assert(GetResourceKvpFloat('whole_float') == 1.0); assert(GetResourceKvpInt('whole_float') == 1); assert(GetResourceKvpInt('negative_zero') == 0); assert(GetResourceKvpInt('float_integer') == 1065353216); assert(1.0 / GetResourceKvpFloat('negative_zero') == math.huge)")
            .exec()?;
        let read_bytes = |key: &[u8]| store.get("probe", key, |value| Ok(value.to_vec()));
        assert_eq!(read_bytes(b"integer_float")?.unwrap()[0], 0xca);
        assert_eq!(read_bytes(b"whole_float")?.unwrap(), [0x01]);
        assert_eq!(read_bytes(b"negative_zero")?.unwrap(), [0x00]);
        lua.load("SetResourceKvp('wrong_type', 'text')").exec()?;
        let error = lua
            .load("return GetResourceKvpInt('wrong_type')")
            .eval::<i32>()
            .expect_err("a string value must fail an integer read");
        assert!(
            error
                .to_string()
                .contains("native 00000000557b586a: bad cast"),
            "{error}"
        );
        lua.load("SetResourceKvpFloat('fractional_float', 1.25); SetResourceKvpFloat('out_of_range_float', 2147483648.0)")
            .exec()?;
        for key in ["fractional_float", "out_of_range_float"] {
            let error = lua
                .load(format!("return GetResourceKvpInt('{key}')"))
                .eval::<i32>()
                .expect_err("non-integral and out-of-range floats must fail integer reads");
            assert!(
                error
                    .to_string()
                    .contains("native 00000000557b586a: bad cast"),
                "{error}"
            );
        }
        Ok(())
    }

    #[test]
    fn starts_resource_scripts_with_persistent_kvp_bindings() -> Result<()> {
        let root = tempfile::tempdir()?;
        let resources = root.path().join("resources");
        let resource = resources.join("probe");
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'",
        )?;
        let mut config = ServerConfig::default();
        config.server_root = root.path().to_path_buf();
        config.resources_dir = resources.clone();
        config.start_resources.push("probe".to_owned());

        fs::write(
            resource.join("server.lua"),
            r#"
assert(GetConvar('sv_kvsName') == nil)
SetConvar('sv_kvsName', 'startup_probe')
SetResourceKvpInt('restart', 41)
SetResourceKvpIntNoSync('nosync', 42)
SetConvar('sv_kvsName', 'other')
assert(GetResourceKvpInt('restart') == 41)
FlushResourceKvp()
kvp_startup_verified = true
"#,
        )?;
        let catalog = ResourceCatalog::discover(&resources)?;
        let first = ScriptRuntime::start(&catalog, &config)?;
        assert!(
            first.lifecycle.resources.borrow()[0]
                ._lua
                .globals()
                .get::<bool>("kvp_startup_verified")?
        );
        assert!(root.path().join("db/startup_probe/kvp.sqlite3").is_file());
        assert!(!root.path().join("db/other").exists());
        drop(first);

        fs::write(
            resource.join("server.lua"),
            r#"
SetConvar('sv_kvsName', 'startup_probe')
assert(GetResourceKvpInt('restart') == 41)
assert(GetResourceKvpInt('nosync') == 42)
kvp_restart_verified = true
"#,
        )?;
        let catalog = ResourceCatalog::discover(&resources)?;
        let second = ScriptRuntime::start(&catalog, &config)?;
        assert!(
            second.lifecycle.resources.borrow()[0]
                ._lua
                .globals()
                .get::<bool>("kvp_restart_verified")?
        );
        Ok(())
    }
}
