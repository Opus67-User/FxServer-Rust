use super::*;
use crate::config::ServerConfig;

#[test]
fn ordered_keys_with_pending_changes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = KvpStore::new(root.path(), StartupState::new(&ServerConfig::default()));
    let key = |i| format!("large_{i:05}");
    let db = store.connection()?;
    let transaction = db.sql.unchecked_transaction()?;
    {
        let mut insert = transaction.prepare(UPSERT)?;
        for i in 0..16384 {
            insert.execute(params![
                format!("res:probe:{}", key(i * 2)).as_bytes(),
                b"a"
            ])?;
        }
        insert.execute(params![b"res:probe:next", b"a"])?;
    }
    transaction.commit()?;
    drop(db);
    for i in 0..4096 {
        store.mutate("probe", key(i * 8).as_bytes(), None, false)?;
        store.mutate("probe", key(i * 8 + 2).as_bytes(), Some(b"b"), false)?;
        store.mutate("probe", key(i * 8 + 7).as_bytes(), Some(b"c"), false)?;
    }
    store.mutate("probe", b"next", Some(b"d"), false)?;
    assert_eq!(store.connection()?.journal.borrow().pending.len(), 12289);
    let prefix = b"res:probe:large_";
    let keys = store.collect_keys(prefix)?;
    assert_eq!(keys.len(), 16384);
    for (i, actual) in keys.iter().enumerate() {
        let index = i / 4 * 8 + [2, 4, 6, 7][i % 4];
        assert_eq!(actual, format!("res:probe:{}", key(index)).as_bytes());
    }
    drop(keys);
    let start = std::time::Instant::now();
    for _ in 0..if cfg!(debug_assertions) { 1 } else { 100 } {
        assert_eq!(store.collect_keys(prefix)?.len(), 16384);
    }
    eprintln!("collect_keys {:?}", start.elapsed());
    Ok(())
}
