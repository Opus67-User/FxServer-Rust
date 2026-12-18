use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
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

fn fingerprint(files: &[(String, PathBuf)], balanced: bool) -> io::Result<String> {
    const WORKERS: usize = 4;
    let mut groups = vec![Vec::new(); WORKERS];
    let mut opened = Vec::with_capacity(files.len());
    for (i, (_, path)) in files.iter().enumerate() {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            options.share_mode(FILE_SHARE_READ);
        }
        let file = options.open(path)?;
        if !balanced {
            groups[i / files.len().div_ceil(WORKERS)].push(i);
        }
        opened.push(file);
    }
    if balanced {
        let mut order = opened
            .iter()
            .enumerate()
            .map(|(i, f)| Ok((f.metadata()?.len(), i)))
            .collect::<io::Result<Vec<_>>>()?;
        order.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
        let mut loads = [0u64; WORKERS];
        for (size, i) in order {
            let group = (0..WORKERS).min_by_key(|&j| loads[j]).unwrap();
            loads[group] += size;
            groups[group].push(i);
        }
    }
    let mut digests = vec![[0u8; 32]; files.len()];
    let opened = &opened;
    std::thread::scope(|scope| -> io::Result<()> {
        let tasks = groups
            .into_iter()
            .map(|group| {
                scope.spawn(move || -> io::Result<Vec<_>> {
                    let mut buffer = [0; 65536];
                    let mut out = Vec::new();
                    for index in group {
                        let mut file = &opened[index];
                        let mut sha = Sha256::new();
                        loop {
                            let count = file.read(&mut buffer)?;
                            if count == 0 {
                                break;
                            }
                            sha.update(&buffer[..count]);
                        }
                        out.push((index, <[u8; 32]>::from(sha.finalize())));
                    }
                    Ok(out)
                })
            })
            .collect::<Vec<_>>();
        for job in tasks {
            for (i, digest) in job.join().unwrap()? {
                digests[i] = digest;
            }
        }
        Ok(())
    })?;
    let mut sha = Sha256::new();
    for ((name, _), digest) in files.iter().zip(digests) {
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
                let digest = fingerprint(&files, balanced)?;
                let elapsed = start.elapsed().as_micros();
                assert_eq!(digest, expected, "{name}");
                println!("HASH {name} {} {trial} {balanced} {elapsed}", files.len());
            }
        }
    }
    Ok(())
}
