use std::{collections::BTreeMap, hint::black_box, time::Instant};

use sha2::{Digest, Sha256};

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

#[test]
#[ignore = "release profile of uncached resource loads and literal parsing"]
fn profile_cold_manifests() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut files = Vec::new();
    for index in 0..1000 {
        let name = format!("resource{index}");
        let path = root.path().join(&name);
        fs::create_dir(&path)?;
        let file = path.join("fxmanifest.lua");
        fs::write(&file, if index < 900 { STATIC } else { DYNAMIC })?;
        files.push((name, path, file));
    }
    let expected = manifest::read(&files[0].2)?;
    for (kind, group) in [("static", &files[..900]), ("dynamic", &files[900..])] {
        let start = Instant::now();
        let mut loaded = Vec::with_capacity(group.len());
        for (name, path, file) in group {
            loaded.push(ResourceCatalog::load_resource(
                root.path(),
                path,
                file,
                false,
                name,
                None,
            )?);
        }
        println!("{kind} {} loads {:?}", loaded.len(), start.elapsed());
        for resource in loaded {
            assert_eq!(entries(&resource.metadata), entries(&expected));
            assert_eq!(resource.fingerprint.is_some(), kind == "static");
        }
    }
    let path = files[0].2.canonicalize()?;
    let source = STATIC.as_bytes();
    let fingerprint = startup::fingerprint(&path, source);
    for single_scan in [false, true] {
        let start = Instant::now();
        for _ in 0..100_000 {
            let bytes = black_box(source).to_vec();
            let key = if single_scan {
                Some((path.clone(), Sha256::digest(&bytes).into()))
            } else {
                startup::fingerprint(&path, &bytes)
            };
            let metadata = manifest::evaluate(&path, bytes, key.is_some())?;
            assert_eq!(key, fingerprint);
            black_box(metadata);
        }
        println!(
            "known static single_scan={single_scan} {:?}",
            start.elapsed()
        );
    }
    Ok(())
}
