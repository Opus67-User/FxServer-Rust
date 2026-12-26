use std::collections::BTreeMap;

use super::*;

const STATIC: &str =
    "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'a.lua'\nserver_script 'b.lua'\nversion '1'";
const DYNAMIC: &str = "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'a.lua'\nserver_script 'b.lua'\nversion(tostring(1))";

fn entries(manifest: &Manifest) -> BTreeMap<&[u8], &[Vec<u8>]> {
    manifest.all_entries().collect()
}

#[test]
fn reload_preserves_metadata_and_invalidates_changed_or_dynamic_sources() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("unit");
    fs::create_dir(&path)?;
    let file = path.join("fxmanifest.lua");
    let load = |previous: Lookup<'_>| {
        ResourceCatalog::load_resource(root.path(), &path, &file, false, "unit", previous)
    };
    fs::write(&file, STATIC)?;
    let original = load(None)?;
    let cached = |_: &str| Some(original.clone());
    assert!(Rc::ptr_eq(&original, &load(Some(&cached))?));
    fs::write(&file, STATIC.replace("'1'", "'2'"))?;
    let changed = load(Some(&cached))?;
    assert!(!Rc::ptr_eq(&original, &changed));
    assert_eq!(changed.metadata.entries(b"version"), [b"2".to_vec()]);
    fs::write(&file, DYNAMIC)?;
    let dynamic = load(Some(&|_| Some(changed.clone())))?;
    assert!(dynamic.fingerprint.is_none());
    assert_eq!(entries(&dynamic.metadata), entries(&original.metadata));
    let reload = load(Some(&|_| Some(dynamic.clone())))?;
    assert!(!Rc::ptr_eq(&dynamic, &reload));
    assert_eq!(entries(&reload.metadata), entries(&dynamic.metadata));
    fs::write(&file, STATIC)?;
    let restored = load(Some(&|_| Some(reload.clone())))?;
    assert_eq!(restored.fingerprint, original.fingerprint);
    assert_eq!(entries(&restored.metadata), entries(&original.metadata));
    Ok(())
}
