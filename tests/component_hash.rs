#[path = "../src/components/windows/hashing.rs"]
mod hashing;

use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Instant,
};

fn walk(dir: &Path, names: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), names)?;
        } else if kind.is_file() {
            names.push(entry.path());
        } else {
            panic!("Unexpected link");
        }
    }
    Ok(())
}

fn fingerprint(
    files: &[(String, PathBuf)],
    balanced: bool,
    workers: usize,
) -> anyhow::Result<String> {
    let mut locked = Vec::with_capacity(files.len());
    for (name, path) in files {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            options.share_mode(FILE_SHARE_READ);
        }
        locked.push((name.clone(), options.open(path)?, [0; 32]));
    }
    if balanced {
        hashing::hash_files(&mut locked, workers)?;
    } else {
        let batch = locked.len().div_ceil(workers).max(1);
        std::thread::scope(|scope| -> anyhow::Result<()> {
            let jobs: Vec<_> = locked
                .chunks_mut(batch)
                .map(|group| scope.spawn(move || hashing::hash_files(group, 1)))
                .collect();
            for job in jobs {
                job.join().unwrap()?;
            }
            Ok(())
        })?;
    }
    let mut sha = Sha256::new();
    for (name, _, digest) in locked {
        sha.update(name.as_bytes());
        sha.update([0]);
        sha.update(digest);
    }
    Ok(sha
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[test]
fn preserves_the_ordered_digest_for_different_file_sizes_and_worker_counts() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let mut files = Vec::new();
    let mut expected = Sha256::new();
    for (index, length) in [0, 0, 65_537, 1, 200_000, 65_536, 1, 2]
        .into_iter()
        .enumerate()
    {
        let name = format!("asset-{}", 10 - index);
        let path = directory.path().join(&name);
        let data = vec![index as u8; length];
        fs::write(&path, &data)?;
        expected.update(name.as_bytes());
        expected.update([0]);
        expected.update(Sha256::digest(&data));
        files.push((name, path));
        let digest: String = expected
            .clone()
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for workers in 1..=4 {
            assert_eq!(fingerprint(&files, true, workers)?, digest);
        }
    }
    let original = fingerprint(&files, true, 4)?;
    fs::write(&files[2].1, vec![7; 65_537])?;
    assert_ne!(fingerprint(&files, true, 4)?, original);
    Ok(())
}

#[test]
#[ignore = "requires an extracted Windows 38790 FXServer artifact"]
fn compare_component_hash_schedules() -> anyhow::Result<()> {
    let root = PathBuf::from(std::env::var("FX_HASH_ARTIFACT")?);
    for (name, path, expected) in [
        (
            "components",
            "",
            "5ee9648956501050a0e5e1c8a8b692291234f6a1be6396d46c2221f787211093",
        ),
        (
            "monitor",
            "citizen/system_resources/monitor",
            "0cef0bd197524f97e97f1f907f9b8fbebc06a2e6471fddeb2173143cfa91e07a",
        ),
        (
            "mono",
            "citizen/clr2",
            "1b2568014e13406f2f6171f362298feff221c179d23f5836e00e72b28e2628a3",
        ),
    ] {
        let mut paths = Vec::new();
        if path.is_empty() {
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let key = entry.file_name().to_str().unwrap().to_ascii_lowercase();
                if key == "components.json" || key.ends_with(".dll") {
                    assert!(entry.file_type()?.is_file());
                    paths.push(entry.path());
                }
            }
        } else {
            walk(&root.join(path), &mut paths)?;
        }
        let mut files = paths
            .into_iter()
            .map(|p| {
                let key = p
                    .strip_prefix(&root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                (key, p)
            })
            .collect::<Vec<_>>();
        files.sort_unstable();
        for trial in 0..=16 {
            for balanced in [trial % 2 == 0, trial % 2 != 0] {
                let start = Instant::now();
                let digest = fingerprint(&files, balanced, 4)?;
                let elapsed = start.elapsed().as_micros();
                assert_eq!(digest, expected, "{name}");
                println!("HASH {name} {} {trial} {balanced} {elapsed}", files.len());
            }
        }
    }
    Ok(())
}
