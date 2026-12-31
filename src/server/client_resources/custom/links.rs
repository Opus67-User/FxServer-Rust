use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        mpsc::{Sender, channel},
    },
};

use anyhow::{Result, ensure};

use super::{Asset, Streams, index, packed::Source};

const NOTICE: &str = "these files are hard links - they do not take up any disk space.txt";

enum Job {
    Keep(Arc<Streams>),
    RemoveUnused(PathBuf, BTreeSet<PathBuf>),
}

static WORKER: LazyLock<Option<Sender<Job>>> = LazyLock::new(|| {
    let (sender, jobs) = channel();
    std::thread::Builder::new()
        .name("stream-links".into())
        .spawn(move || {
            for job in jobs {
                let _ = match job {
                    Job::Keep(streams) => link_streams(&streams),
                    Job::RemoveUnused(directory, used) => remove_folders(&directory, &used),
                };
            }
        })
        .ok()?;
    Some(sender)
});

fn queue(job: Job) {
    if let Some(worker) = WORKER.as_ref() {
        let _ = worker.send(job);
    }
}

pub(super) fn keep<'a>(resources: impl IntoIterator<Item = &'a Arc<Streams>>) {
    for streams in resources {
        queue(Job::Keep(Arc::clone(streams)));
    }
}

pub(super) fn remove_unused<'a>(
    server_root: &Path,
    resources: impl IntoIterator<Item = &'a Arc<Streams>>,
) {
    let used = resources
        .into_iter()
        .filter_map(|streams| Some(sources(streams).next()?.1.links().to_owned()));
    if let Ok(root) = server_root.canonicalize() {
        queue(Job::RemoveUnused(
            root.join(index::DIRECTORY),
            used.collect(),
        ));
    }
}

fn sources(streams: &Streams) -> impl Iterator<Item = (&str, &Source)> {
    streams
        .entries
        .iter()
        .filter_map(|(name, file)| match &file.bytes {
            Asset::Source(source) => Some((name.as_ref(), source)),
            Asset::Memory(_) => None,
        })
}

fn is_link(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn link_streams(streams: &Streams) -> Result<()> {
    let mut missing: BTreeMap<_, _> = sources(streams)
        .map(|(name, source)| (source.hash(), (name, source)))
        .collect();
    let Some((_, (_, source))) = missing.first_key_value() else {
        return Ok(());
    };
    let folder = source.links().to_owned();
    match fs::create_dir(&folder) {
        Ok(()) => fs::write(folder.join(NOTICE), "")?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    ensure!(
        fs::symlink_metadata(&folder)?.is_dir(),
        "redirected stream links"
    );
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| is_link(name)) else {
            continue;
        };
        if missing.remove(name).is_none() {
            let _ = fs::remove_file(entry.path());
        }
    }
    for (hash, (name, source)) in missing {
        if source.original(name).is_ok() {
            fs::hard_link(source.path(name), folder.join(hash))?;
        }
    }
    Ok(())
}

fn remove_folders(directory: &Path, used: &BTreeSet<PathBuf>) -> Result<()> {
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "redirected stream index"
    );
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir()
            && path.extension().is_some_and(|end| end == index::LINKS)
            && !used.contains(&path)
        {
            let _ = fs::remove_dir_all(path);
        }
    }
    Ok(())
}
