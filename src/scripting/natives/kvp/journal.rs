use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::mpsc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};

use super::{DELETE, KeyFilter, UPSERT};

const MAX_BYTES: usize = 1024 * 1024;
const HEADER: usize = 12;
const DELETED: u32 = u32::MAX;
const FLUSH_DELAY: Duration = Duration::from_millis(10);

pub(super) enum JournalWrite {
    Direct,
    Journaled,
    SameMembership,
}

pub(super) struct Journal {
    file: File,
    size: usize,
    usable: bool,
    frame: Vec<u8>,
    pub(super) pending: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
    sql_keys: Option<KeyFilter>,
    flusher: Option<mpsc::SyncSender<()>>,
}

fn start_flusher(file: File) -> std::io::Result<mpsc::SyncSender<()>> {
    let (wake, requests) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("kvp-flush".into())
        .spawn(move || {
            while requests.recv().is_ok() {
                std::thread::sleep(FLUSH_DELAY);
                let _ = requests.try_recv();
                if let Err(error) = file.sync_all() {
                    crate::console::error!(
                        "Resource KVP could not be saved to the disk: {error}. Check the disk of the server data folder."
                    );
                }
            }
        })?;
    Ok(wake)
}

impl Journal {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(path)?;
        #[cfg(unix)]
        File::open(path.parent().context("missing KVP journal directory")?)?.sync_all()?;
        ensure!(
            file.metadata()?.len() <= MAX_BYTES as u64,
            "oversized KVP journal"
        );
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let mut pending = BTreeMap::new();
        let mut size = 0;
        while bytes.len() - size >= HEADER {
            let frame = &bytes[size..];
            let key_len = u32::from_le_bytes(frame[..4].try_into()?) as usize;
            let value_len = u32::from_le_bytes(frame[4..8].try_into()?);
            let payload = if value_len == DELETED {
                0
            } else {
                value_len as usize
            };
            let len = HEADER as u64 + key_len as u64 + payload as u64;
            ensure!(len <= MAX_BYTES as u64, "invalid KVP journal frame length");
            let Some(record) = frame.get(..len as usize) else {
                break;
            };
            let end = record.len() - 4;
            ensure!(
                crc32fast::hash(&record[..end]).to_le_bytes() == record[end..],
                "invalid KVP journal checksum"
            );
            let key = &record[8..8 + key_len];
            let value = (value_len != DELETED).then(|| record[8 + key_len..end].to_vec());
            pending.insert(key.to_vec(), value);
            size += record.len();
        }
        if size != bytes.len() {
            file.set_len(size as u64)?;
            file.seek(SeekFrom::Start(size as u64))?;
            file.sync_all()?;
        }
        Ok(Self {
            file,
            size,
            usable: true,
            frame: Vec::new(),
            pending,
            sql_keys: None,
            flusher: None,
        })
    }

    pub(super) fn latest(&self, key: &[u8]) -> Option<Option<&[u8]>> {
        let header = self.frame.get(..8)?;
        let key_end = 8 + key.len();
        if header[..4] != (key.len() as u32).to_le_bytes() || self.frame.get(8..key_end)? != key {
            return None;
        }
        Some(
            (header[4..] != DELETED.to_le_bytes())
                .then(|| &self.frame[key_end..self.frame.len() - 4]),
        )
    }

    pub(super) fn record(
        &mut self,
        db: &Connection,
        key: &[u8],
        value: Option<&[u8]>,
    ) -> Result<JournalWrite> {
        let size = HEADER + key.len() + value.map_or(0, <[u8]>::len);
        if size > MAX_BYTES {
            return Ok(JournalWrite::Direct);
        }
        if self.size + size > MAX_BYTES {
            self.checkpoint(db)?;
        }
        ensure!(self.usable, "KVP journal requires recovery");
        self.frame.clear();
        self.frame
            .extend_from_slice(&(key.len() as u32).to_le_bytes());
        self.frame
            .extend_from_slice(&value.map_or(DELETED, |v| v.len() as u32).to_le_bytes());
        self.frame.extend_from_slice(key);
        if let Some(value) = value {
            self.frame.extend_from_slice(value);
        }
        let checksum = crc32fast::hash(&self.frame);
        self.frame.extend_from_slice(&checksum.to_le_bytes());
        if let Err(error) = self.file.write_all(&self.frame) {
            self.frame.clear();
            self.usable = self
                .file
                .set_len(self.size as u64)
                .and_then(|()| {
                    self.file
                        .seek(SeekFrom::Start(self.size as u64))
                        .map(|_| ())
                })
                .and_then(|()| self.file.sync_all())
                .is_ok();
            return Err(error).context("cannot append KVP journal");
        }
        self.size += size;
        let previous = self.pending.insert(key.to_vec(), value.map(<[u8]>::to_vec));
        if previous.is_some_and(|prior| prior.is_some() == value.is_some()) {
            Ok(JournalWrite::SameMembership)
        } else {
            Ok(JournalWrite::Journaled)
        }
    }

    pub(super) fn flush_soon(&mut self) -> Result<()> {
        if self.flusher.is_none() {
            let started = self.file.try_clone().and_then(start_flusher);
            self.flusher = started.ok();
        }
        match &self.flusher {
            Some(flusher)
                if !matches!(
                    flusher.try_send(()),
                    Err(mpsc::TrySendError::Disconnected(()))
                ) =>
            {
                Ok(())
            }
            _ => self.flush(),
        }
    }

    pub(super) fn flush(&self) -> Result<()> {
        ensure!(self.usable, "KVP journal requires recovery");
        if self.size != 0 {
            self.file.sync_all().context("cannot flush KVP journal")?;
        }
        Ok(())
    }

    pub(super) fn initialize_key_filter(&mut self, db: &Connection) {
        self.sql_keys = KeyFilter::load(db).ok().flatten();
    }

    pub(super) fn note_sql_write(&mut self, key: &[u8]) {
        if let Some(filter) = self.sql_keys.as_mut() {
            filter.insert(key);
        }
    }

    pub(super) fn may_contain_sql_key(&self, key: &[u8]) -> bool {
        self.sql_keys
            .as_ref()
            .is_none_or(|keys| keys.may_contain(key))
    }

    pub(super) fn checkpoint(&mut self, db: &Connection) -> Result<()> {
        self.frame.clear();
        ensure!(self.usable, "KVP journal requires recovery");
        if self.pending.is_empty() {
            return Ok(());
        }
        let transaction = db.unchecked_transaction()?;
        {
            let mut put = transaction.prepare_cached(UPSERT)?;
            let mut delete = transaction.prepare_cached(DELETE)?;
            for (key, value) in &self.pending {
                if let Some(value) = value {
                    put.execute(params![key, value])?;
                } else {
                    delete.execute([key])?;
                }
            }
        }
        transaction.commit()?;
        if let Some(filter) = self.sql_keys.as_mut() {
            for (key, value) in &self.pending {
                if value.is_some() {
                    filter.insert(key);
                }
            }
        }
        self.usable = false;
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.sync_all()?;
        self.size = 0;
        self.pending.clear();
        self.usable = true;
        Ok(())
    }
}
