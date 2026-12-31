use std::fs;

use anyhow::Result;

use super::*;

#[test]
fn compact_numbers_match_messagepack_and_keep_fallbacks() -> Result<()> {
    for number in -33_i32..=128 {
        let packed = rmp_serde::to_vec(&number)?;
        assert_eq!(decode_native_int(&packed)?, number);
        assert_eq!(decode_native_float(&packed)?, number as f32);
    }
    for value in [
        -0.0,
        1.25,
        -0.5,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ] {
        let packed = rmp_serde::to_vec(&value)?;
        let expected = normalize_float(rmp_serde::from_slice::<f32>(&packed)?);
        assert_eq!(decode_native_float(&packed)?.to_bits(), expected.to_bits());
    }
    assert!(decode_native_int(&[0xd0]).is_err());
    assert!(decode_native_float(&[0xca, 0, 0, 0]).is_err());
    Ok(())
}

#[test]
fn cache_retains_hot_keys_during_a_scan_and_replaces_overwritten_entries() {
    let mut cache = ReadCache {
        key: b"hot".to_vec(),
        ..Default::default()
    };
    cache.insert(b"initial");
    for index in 0..MAX_CACHED_KEYS * 2 {
        assert_eq!(cache.values.to_back(&b"hot"[..]).unwrap(), b"initial");
        cache.key = index.to_le_bytes().to_vec();
        cache.insert(b"cold");
    }
    assert_eq!(cache.values.len(), MAX_CACHED_KEYS);
    assert!(!cache.values.contains_key(&0usize.to_le_bytes()[..]));
    cache.key = b"hot".to_vec();
    cache.values.remove(&cache.key);
    cache.insert(b"replacement");
    assert_eq!(&cache.values[&b"hot"[..]], b"replacement");
}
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
        .load("assert(GetResourceKvpInt('key') == 0 and GetResourceKvpString('pending') == nil)")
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
    let count = competing.query_row("SELECT count(*) FROM kvp", [], |row| row.get::<_, i32>(0))?;
    assert_eq!(count, 0);
    Ok(())
}

#[test]
fn writes_reach_the_journal_at_once_and_the_database_later() -> Result<()> {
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
    assert_eq!(store.get("probe", b"key", decode_native_int)?, Some(1));
    let on_disk = || Journal::open(&root.path().join("db/default/kvp.redo-v1"));
    assert_eq!(
        on_disk()?.pending.get(b"res:probe:other".as_slice()),
        Some(&Some(vec![2]))
    );
    store.delete("probe", b"other", true)?;
    assert_eq!(
        on_disk()?.pending.get(b"res:probe:other".as_slice()),
        Some(&None)
    );
    store.flush()?;
    assert!(stored().is_err());
    store.property(b"rocksdb.estimate-num-keys")?;
    assert_eq!(stored()?, vec![1]);
    assert!(on_disk()?.pending.is_empty());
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
fn repeated_journal_writes_reuse_keys_and_refresh_values() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = test_store(root.path());
    let lua = Lua::new();
    register(&lua, &lua.globals(), "probe", Rc::clone(&store))?;
    lua.load(
        r#"
SetResourceKvpIntNoSync('p_b', 1)
SetResourceKvpIntNoSync('p_a', 2)
SetResourceKvpInt('other', 0)
old = StartFindKvp('p_')
assert(GetResourceKvpInt('p_b') == 1 and GetResourceKvpInt('p_a') == 2)
"#,
    )
    .exec()?;
    let original = store.find_snapshot.borrow().as_ref().unwrap().keys.clone();
    store.put_int("other", b"p_c", 99, false)?;
    lua.load(
        r#"
SetResourceKvpIntNoSync('p_b\0ignored', 3)
assert(GetResourceKvpInt('p_b') == 3)
SetResourceKvpIntNoSync('p_a', 4)
SetResourceKvpIntNoSync('p_b', 7)
DeleteResourceKvpNoSync('p_missing')
DeleteResourceKvpNoSync('p_missing')
assert(GetResourceKvpInt('p_b') == 7 and GetResourceKvpInt('p_a') == 4)
local same = StartFindKvp('p_')
assert(FindKvp(same) == 'p_a' and FindKvp(same) == 'p_b' and FindKvp(same) == nil)
EndFindKvp(same)
"#,
    )
    .exec()?;
    assert!(Rc::ptr_eq(
        &original,
        &store.find_snapshot.borrow().as_ref().unwrap().keys
    ));
    lua.load(
        r#"
SetResourceKvpIntNoSync('p_missing', 5)
local added = StartFindKvp('p_')
DeleteResourceKvpNoSync('p_b')
local fewer = StartFindKvp('p_')
SetResourceKvpInt('other', 6)
DeleteResourceKvpNoSync('p_a')
local current = StartFindKvp('p_')
assert(FindKvp(old) == 'p_a' and FindKvp(old) == 'p_b' and FindKvp(old) == nil)
assert(FindKvp(added) == 'p_a' and FindKvp(added) == 'p_b' and FindKvp(added) == 'p_missing')
assert(FindKvp(fewer) == 'p_a' and FindKvp(fewer) == 'p_missing' and FindKvp(fewer) == nil)
assert(FindKvp(current) == 'p_missing' and FindKvp(current) == nil)
EndFindKvp(old)
EndFindKvp(added)
EndFindKvp(fewer)
EndFindKvp(current)
"#,
    )
    .exec()?;
    Ok(())
}

#[test]
fn cached_keys_follow_insertions_and_deletions_across_checkpoint_boundaries() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = test_store(root.path());
    store.put("unit", b"key_\xff", b"one", true)?;
    store.put("unit", b"key_a", b"two", true)?;
    let scan = || -> Result<Rc<[Vec<u8>]>> {
        let handle = store.start_find("unit", b"key_")?;
        store.end_find(handle);
        let keys = store.find_snapshot.borrow().as_ref().unwrap().keys.clone();
        assert_eq!(keys, store.collect_keys(b"res:unit:key_")?);
        Ok(keys)
    };
    let original = scan()?;
    store.put("unit", b"key_\xff", b"changed", false)?;
    assert!(Rc::ptr_eq(&original, &scan()?));
    store.put("unit", b"key_z", b"new", false)?;
    assert_eq!(scan()?.len(), 3);
    store.put("unit", b"other", b"checkpoint", true)?;
    store.delete("unit", b"key_a", false)?;
    assert_eq!(scan()?.len(), 2);
    store.delete("unit", b"key_z", true)?;
    assert_eq!(scan()?.len(), 1);
    store.delete("unit", b"key_\xff", false)?;
    assert!(scan()?.is_empty());
    store.put("unit", b"key_a", b"again", false)?;
    assert_eq!(scan()?.len(), 1);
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
local wrapped = StartFindKvp('pre_')
assert(FindKvp(wrapped + 0x100000000) == 'pre_b')
assert(select('#', FindKvp(wrapped)) == 1)
EndFindKvp(wrapped)
local indirect = StartFindKvp('pre_')
local calls = 0
local proxy = setmetatable({}, {__data = function() calls = calls + 1 return indirect end})
assert(FindKvp(proxy) == 'pre_b' and calls == 1)
assert(FindKvp(2147483647) == nil)
EndFindKvp(indirect)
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
    first
        .load(
            "SetResourceKvp('pre_b', ''); SetResourceKvp('pre_a', ''); SetResourceKvp('other', '')",
        )
        .exec()?;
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
            .test_lua()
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
            .test_lua()
            .globals()
            .get::<bool>("kvp_restart_verified")?
    );
    Ok(())
}
