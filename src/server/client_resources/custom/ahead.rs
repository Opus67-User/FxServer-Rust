use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
};

use super::{
    MAX_RESOURCE_BYTES, PreparedStreams, READERS, Streams, index, list_streams, packed,
    prepare_listed,
};

const RESOURCES_AT_ONCE: usize = 8;

pub(super) struct Ready {
    files: Vec<index::Entry>,
    prepared: PreparedStreams,
}

pub(super) struct Ahead(Mutex<BTreeMap<PathBuf, Job>>);

struct Job {
    claimed: Arc<AtomicBool>,
    ready: Receiver<Ready>,
}

struct Task {
    root: PathBuf,
    claimed: Arc<AtomicBool>,
    done: SyncSender<Ready>,
}

impl Ahead {
    pub(super) fn start(server_root: &Arc<Path>, resources: Vec<PathBuf>) -> Self {
        let mut jobs = BTreeMap::new();
        let mut tasks = Vec::new();
        for root in resources {
            let (done, ready) = sync_channel(1);
            let claimed = Arc::<AtomicBool>::default();
            let job = Job {
                claimed: claimed.clone(),
                ready,
            };
            jobs.insert(root.clone(), job);
            tasks.push(Task {
                root,
                claimed,
                done,
            });
        }
        let threads = thread::available_parallelism()
            .map_or(0, |count| count.get() - 1)
            .min(RESOURCES_AT_ONCE)
            .min(tasks.len());
        let tasks = Arc::new(Mutex::new(tasks.into_iter()));
        let used = Arc::new(AtomicUsize::new(0));
        for _ in 0..threads {
            let watched = crate::watchdog::current();
            let (tasks, used, server_root) = (tasks.clone(), used.clone(), server_root.clone());
            let _ = thread::Builder::new()
                .name("stream-reader".into())
                .spawn(move || {
                    crate::watchdog::adopt(watched);
                    let next = || tasks.lock().unwrap_or_else(|e| e.into_inner()).next();
                    while let Some(task) = next() {
                        if !task.claimed.swap(true, Ordering::AcqRel)
                            && let Some(ready) = read(&task, &used, &server_root)
                        {
                            let _ = task.done.send(ready);
                        }
                    }
                });
        }
        Self(Mutex::new(jobs))
    }

    pub(super) fn take(&self, root: &Path) -> Option<Ready> {
        let mut jobs = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let job = jobs.remove(root)?;
        drop(jobs);
        let reading = job.claimed.swap(true, Ordering::AcqRel);
        reading.then(|| job.ready.recv().ok()).flatten()
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        let jobs = self.0.get_mut().unwrap_or_else(|e| e.into_inner());
        for job in jobs.values() {
            job.claimed.store(true, Ordering::Release);
        }
    }
}

impl Ready {
    pub(super) fn accept(
        mut self,
        files: &[index::Entry],
        budget: usize,
    ) -> Option<PreparedStreams> {
        let used = self.prepared.streams.file_bytes;
        let same = self.files == files && budget as u64 >= packed::PACK_THRESHOLD;
        self.prepared.remaining = budget.checked_sub(used)?;
        same.then_some(self.prepared)
    }
}

fn read(task: &Task, used: &AtomicUsize, server_root: &Path) -> Option<Ready> {
    let budget = MAX_RESOURCE_BYTES.checked_sub(used.load(Ordering::Relaxed))?;
    if (budget as u64) < packed::PACK_THRESHOLD {
        return None;
    }
    let files = list_streams(&task.root).ok()?;
    let prepared = prepare_listed(
        &task.root,
        files.clone(),
        Streams::default(),
        budget,
        Some(server_root),
        READERS,
    )
    .ok()?;
    used.fetch_add(prepared.streams.file_bytes, Ordering::Relaxed);
    Some(Ready { files, prepared })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use anyhow::Result;

    use super::super::CustomResources;
    use super::*;
    use crate::resources::ResourceCatalog;

    #[test]
    fn files_that_change_after_they_were_read_ahead_are_noticed() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("clothes");
        fs::create_dir_all(root.join("stream"))?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'",
        )?;
        fs::write(root.join("stream/shirt.ytd"), b"old")?;
        let catalog = ResourceCatalog::discover(directory.path())?;
        let definition = catalog.resource("clothes").unwrap();
        let task = Task {
            root: definition.root.clone(),
            claimed: Arc::default(),
            done: sync_channel(1).0,
        };
        let ready = || read(&task, &AtomicUsize::new(0), directory.path()).unwrap();
        let start = |ahead| {
            let mut custom = CustomResources::new(directory.path());
            if ahead {
                custom.begin_startup(vec![definition.root.clone()]);
            }
            custom.start("clothes", definition)?;
            custom.finish_startup();
            let package = custom.configuration(&[]).next().unwrap();
            Ok::<_, anyhow::Error>(serde_json::to_value(package)?)
        };

        let files = list_streams(&definition.root)?;
        assert!(ready().accept(&files, MAX_RESOURCE_BYTES).is_some());
        assert!(ready().accept(&files, 2).is_none());
        let old = ready();
        fs::write(root.join("stream/shirt.ytd"), b"changed")?;
        let files = list_streams(&definition.root)?;
        assert!(old.accept(&files, MAX_RESOURCE_BYTES).is_none());

        let expected = start(false)?;
        assert_eq!(
            expected["streamFiles"]["shirt.ytd"]["hash"],
            super::super::sha1_hex(b"changed")
        );
        assert_eq!(start(true)?, expected);
        Ok(())
    }
}
