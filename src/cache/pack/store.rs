//! The pack file of every cached document entry.
use std::path::{Path, PathBuf};

use async_fs_io::{AsyncFile, FsError};
use hashbrown::HashMap;
use tokio::sync::{Mutex, MutexGuard};

use super::readers::Readers;
use super::record::{HEADER_BYTES, PACK_MAGIC, RecordHeader, WrittenAt};
use super::scan::{Scan, Slot};
use crate::cache::CacheKey;

/// Which part of a record a read needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::cache) enum Sections {
    /// The declaration table only.
    Declarations,
    /// The declaration table and the index image.
    Both,
}

/// One record read back: its declaration table and, when read, its index
/// image. Neither section is checked yet; each carries its own digest.
#[derive(Debug)]
pub(in crate::cache) struct PackedDocument {
    bytes: Vec<u8>,
    declarations: usize,
}

impl PackedDocument {
    /// The declaration table image.
    pub(in crate::cache) fn declarations(&self) -> &[u8] {
        &self.bytes[HEADER_BYTES..HEADER_BYTES + self.declarations]
    }

    /// The index image; empty when only the declarations were read.
    pub(in crate::cache) fn index(&self) -> &[u8] {
        &self.bytes[HEADER_BYTES + self.declarations..]
    }
}

/// A record the cache budget counts.
#[derive(Debug, Clone, Copy)]
pub(in crate::cache) struct PackedResident {
    pub(in crate::cache) key: CacheKey,
    pub(in crate::cache) bytes: u64,
    pub(in crate::cache) written: std::time::SystemTime,
}

/// The records of the pack, known once the file was scanned.
pub(super) struct Contents {
    // bounded: one slot per cached document; eviction keeps the pack within
    // the cache budget's entry bound.
    pub(super) slots: HashMap<CacheKey, Slot>,
    pub(super) appender: Option<AsyncFile>,
    /// Whether the file is absent or foreign, to be created at the first
    /// append.
    pub(super) fresh: bool,
    /// Bytes of the records in `slots`.
    pub(super) live: u64,
    /// Bytes of forgotten or superseded records, reclaimed by compaction.
    pub(super) dead: u64,
}

impl std::fmt::Debug for Contents {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Contents")
            .field("records", &self.slots.len())
            .field("live", &self.live)
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl Contents {
    fn of(found: Vec<Slot>, fresh: bool) -> Self {
        let mut contents = Self {
            slots: HashMap::with_capacity(found.len()),
            appender: None,
            fresh,
            live: 0,
            dead: 0,
        };
        for slot in found {
            contents.insert(slot);
        }
        contents
    }

    /// Hold `slot`, superseding any record of its key.
    fn insert(&mut self, slot: Slot) {
        self.live = self.live.saturating_add(slot.header.record_len());
        if let Some(old) = self.slots.insert(slot.header.key(), slot) {
            self.release(old);
        }
    }

    /// Count the record of `slot` as dead.
    fn release(&mut self, slot: Slot) {
        let len = slot.header.record_len();
        self.live = self.live.saturating_sub(len);
        self.dead = self.dead.saturating_add(len);
    }

    /// Whether dead records take as much room as live ones.
    pub(super) fn wasteful(&self) -> bool {
        self.dead > 0 && self.dead >= self.live
    }
}

/// One append-only file holding every document entry of a cache, each a
/// framed record keyed by its [`CacheKey`].
///
/// Opening the cache costs one scan of the record headers, not one file
/// per document: a lookup is a map probe, a read is one positional read
/// through a reused handle, and a publication appends one record. A torn
/// tail, left by a crash, ends the scan and is cut off; a record whose
/// header or sections fail their checks is forgotten and written again.
/// Eviction rewrites the pack without the evicted records.
#[derive(Debug)]
pub(in crate::cache) struct DocumentPack {
    path: PathBuf,
    contents: Mutex<Option<Contents>>,
    pub(super) readers: Readers,
}

impl DocumentPack {
    /// The pack at `path`; it is scanned at its first use.
    pub(in crate::cache) fn new(path: PathBuf) -> Self {
        Self {
            path,
            contents: Mutex::new(None),
            readers: Readers::default(),
        }
    }

    /// Where the pack is.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The scanned contents, scanning the file at the first call.
    pub(super) async fn contents(&self) -> Result<MutexGuard<'_, Option<Contents>>, FsError> {
        let mut contents = self.contents.lock().await;
        if contents.is_none() {
            *contents = Some(self.load().await?);
        }
        Ok(contents)
    }

    async fn load(&self) -> Result<Contents, FsError> {
        match Scan::of(&self.path).await? {
            Scan::Absent | Scan::Foreign => Ok(Contents::of(Vec::new(), true)),
            Scan::Records { slots, end, len } => {
                if end < len {
                    AsyncFile::open_write_at_end(&self.path)
                        .await?
                        .set_len(end)
                        .await?;
                }
                Ok(Contents::of(slots, false))
            }
        }
    }

    /// The record of `key`, reading `sections` of it; `None` when the pack
    /// holds none, or holds a torn one.
    pub(in crate::cache) async fn get(
        &self,
        key: CacheKey,
        sections: Sections,
    ) -> Result<Option<PackedDocument>, FsError> {
        let Some(slot) = self
            .contents()
            .await?
            .as_ref()
            .and_then(|contents| contents.slots.get(&key).copied())
        else {
            return Ok(None);
        };
        let declarations = usize::try_from(slot.header.declarations_len()).unwrap_or(usize::MAX);
        let len = match sections {
            Sections::Declarations => HEADER_BYTES.saturating_add(declarations),
            Sections::Both => usize::try_from(slot.header.record_len()).unwrap_or(usize::MAX),
        };
        let Some(bytes) = self.readers.read_at(&self.path, slot.offset, len).await? else {
            return Ok(None);
        };
        let header = bytes
            .first_chunk::<HEADER_BYTES>()
            .and_then(RecordHeader::decode);
        if header != Some(slot.header) {
            return Ok(None);
        }
        Ok(Some(PackedDocument {
            bytes,
            declarations,
        }))
    }

    /// Forget the record of `key`, whose sections failed their checks; its
    /// bytes stay until the pack is compacted.
    pub(in crate::cache) async fn forget(&self, key: CacheKey) -> Result<(), FsError> {
        if let Some(contents) = self.contents().await?.as_mut()
            && let Some(slot) = contents.slots.remove(&key)
        {
            contents.release(slot);
        }
        Ok(())
    }

    /// Append the record of `key`; its length, header included.
    pub(in crate::cache) async fn append(
        &self,
        key: CacheKey,
        declarations: &[u8],
        index: &[u8],
    ) -> Result<u64, FsError> {
        let header = RecordHeader::new(key, declarations.len(), index.len());
        let sections = [&header.encode()[..], declarations, index];
        let mut guard = self.contents().await?;
        let contents = guard.as_mut().expect("scanned above");
        if contents.fresh {
            let mut file = AsyncFile::create(&self.path).await?;
            file.write_all(&PACK_MAGIC).await?;
            file.flush().await?;
            contents.fresh = false;
        }
        if contents.appender.is_none() {
            contents.appender = Some(AsyncFile::open_append(&self.path).await?);
        }
        let appender = contents.appender.as_mut().expect("opened above");
        let written = Self::write(appender, &sections).await;
        let end = match written {
            Ok(end) => end,
            Err(error) => {
                contents.appender = None;
                return Err(error);
            }
        };
        let len = header.record_len();
        let offset = end.saturating_sub(len);
        contents.insert(Slot { offset, header });
        Ok(len)
    }

    /// Append the sections of one record; the end of the file after it.
    async fn write(appender: &mut AsyncFile, sections: &[&[u8]; 3]) -> Result<u64, FsError> {
        for section in sections {
            appender.write_all(section).await?;
        }
        appender.flush().await?;
        appender.stream_position().await
    }

    /// Whether forgotten and superseded records take as much room as the
    /// live ones, so the pack should be compacted.
    pub(in crate::cache) async fn wasteful(&self) -> Result<bool, FsError> {
        Ok(self
            .contents()
            .await?
            .as_ref()
            .is_some_and(Contents::wasteful))
    }

    /// Every record the budget counts.
    pub(in crate::cache) async fn residents(&self) -> Result<Vec<PackedResident>, FsError> {
        let guard = self.contents().await?;
        let contents = guard.as_ref().expect("scanned above");
        // bounded: one resident per slot, within the cache budget.
        Ok(contents
            .slots
            .values()
            .map(|slot| PackedResident {
                key: slot.header.key(),
                bytes: slot.header.record_len(),
                written: WrittenAt::time(slot.header.written()),
            })
            .collect())
    }
}
