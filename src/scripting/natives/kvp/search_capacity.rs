use super::*;
use crate::config::ServerConfig;

#[test]
fn full_search_table_rejects_uncached_prefix_and_reuses_slot() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Rc::new(KvpStore::new(
        root.path(),
        StartupState::new(&ServerConfig::default()),
    ));
    let lua = Lua::new();
    register(&lua, &lua.globals(), "probe", Rc::clone(&store))?;
    lua.load(
        r#"
for i = 1, 8192 do
    SetResourceKvpIntNoSync(('large_%04d'):format(i), i)
end
FlushResourceKvp()
SetResourceKvpInt('small_key', 1)
for i = 0, 63 do
    assert(StartFindKvp('small_') == i)
end
"#,
    )
    .exec()?;
    let start = std::time::Instant::now();
    lua.load("for i = 1, 256 do assert(StartFindKvp('large_') == -1) end")
        .exec()?;
    eprintln!("rejected scans {:?}", start.elapsed());
    {
        let _unavailable = store.connection.borrow_mut();
        lua.load("assert(StartFindKvp('large_') == -1)").exec()?;
    }
    lua.load(
        r#"
EndFindKvp(37)
local handle = StartFindKvp('large_')
assert(handle == 37)
for i = 1, 8192 do
    assert(FindKvp(handle) == ('large_%04d'):format(i))
end
assert(FindKvp(handle) == nil)
assert(FindKvp(38) == 'small_key')
"#,
    )
    .exec()?;
    Ok(())
}
