//! The cache directory: lookup, atomic publication and bounded eviction.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use async_fs_io::{DirectoryEntryKind, DirectoryReader};
use hashbrown::HashSet;

use super::pack::DocumentPack;
use super::{CacheError, CacheKey, CachePurpose};

/// Upper bounds on what the cache directory retains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheBudget {
    max_entries: usize,
    max_bytes: u64,
}

impl CacheBudget {
    /// At most `max_entries` entries totalling at most `max_bytes`.
    ///
    /// # Errors
    /// Returns [`CacheError::EmptyBudget`] when either bound is zero.
    pub fn try_new(max_entries: usize, max_bytes: u64) -> Result<Self, CacheError> {
        if max_entries == 0 || max_bytes == 0 {
            return Err(CacheError::EmptyBudget);
        }
        Ok(Self {
            max_entries,
            max_bytes,
        })
    }
}

impl Default for CacheBudget {
    /// 4096 entries, 8 GiB.
    fn default() -> Self {
        Self {
            max_entries: 4096,
            max_bytes: 8 << 30,
        }
    }
}

/// The pack file of document entries in a cache directory.
const DOCUMENT_PACK: &str = "documents.pack";

/// A configurable directory of sealed runs, declaration tables and the one
/// pack file of document entries.
///
/// Writers publish a sealed run by renaming a fully written temporary file
/// onto its key path; a run a crash left torn fails its trailer and is
/// rebuilt. Every document entry is a record appended to the pack, found by
/// its key after one scan of the record headers; a torn or damaged record
/// is rebuilt. Eviction removes the least recently written entries, files
/// and records alike, until the cache is within its [`CacheBudget`]. The
/// cache tracks its occupancy after one scan, so a publication within
/// budget scans nothing.
#[derive(Debug, Clone)]
pub struct IndexCache {
    directory: PathBuf,
    budget: CacheBudget,
    occupancy: Arc<Occupancy>,
    pack: Arc<DocumentPack>,
}

/// The entry a publication just added, which eviction keeps.
#[derive(Debug, Clone, Copy)]
pub(super) enum Published<'a> {
    /// A file at this path.
    File(&'a Path),
    /// The pack record of this key.
    Record(CacheKey),
}

/// Entries and bytes the cache holds, known after the first scan and kept
/// current by every publication through this handle and its clones.
#[derive(Debug, Default)]
struct Occupancy(Mutex<Option<(usize, u64)>>);

impl Occupancy {
    /// Count one more entry of `bytes`; whether the cache is known to stay
    /// within `budget`. Unknown occupancy needs a scan.
    fn admit(&self, bytes: u64, budget: CacheBudget) -> bool {
        let mut known = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((entries, total)) = known.as_mut() else {
            return false;
        };
        *entries += 1;
        *total = total.saturating_add(bytes);
        *entries <= budget.max_entries && *total <= budget.max_bytes
    }

    fn reset(&self, entries: usize, bytes: u64) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((entries, bytes));
    }
}

/// Where an entry seen during eviction is held.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    File(PathBuf),
    Record(CacheKey),
}

impl Place {
    fn is(&self, published: Published<'_>) -> bool {
        match (self, published) {
            (Self::File(path), Published::File(kept)) => path == kept,
            (Self::Record(key), Published::Record(kept)) => *key == kept,
            _ => false,
        }
    }
}

/// One cache entry seen during eviction.
struct Resident {
    place: Place,
    bytes: u64,
    written: SystemTime,
}

impl IndexCache {
    /// Open (creating if needed) the cache at `directory`.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn open(directory: PathBuf, budget: CacheBudget) -> Result<Self, CacheError> {
        async_fs_io::ensure_dir(&directory).await?;
        let pack = Arc::new(DocumentPack::new(directory.join(DOCUMENT_PACK)));
        Ok(Self {
            directory,
            budget,
            occupancy: Arc::default(),
            pack,
        })
    }

    /// The cache directory.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The path an entry of `key` is published at.
    #[must_use]
    pub fn path(&self, key: CacheKey, purpose: CachePurpose) -> PathBuf {
        self.directory.join(key.file_name(purpose))
    }

    /// The published entry of `key`, if present.
    ///
    /// # Errors
    /// Returns filesystem failures other than absence.
    pub async fn lookup(
        &self,
        key: CacheKey,
        purpose: CachePurpose,
    ) -> Result<Option<PathBuf>, CacheError> {
        let path = self.path(key, purpose);
        Ok(async_fs_io::try_exists(&path).await?.then_some(path))
    }

    /// The pack of document entries.
    pub(super) fn pack(&self) -> &DocumentPack {
        &self.pack
    }

    /// Count the file just published at `keep`, `published` bytes long,
    /// then remove the oldest entries until the cache fits its budget, never
    /// `keep` itself (it is in use). Temporary files of in-flight writers are
    /// left alone.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn evict(&self, keep: &Path, published: u64) -> Result<(), CacheError> {
        self.evict_except(Published::File(keep), published).await
    }

    /// Count the entry just published, `bytes` long, then remove the oldest
    /// entries other than it until the cache fits its budget. Evicted pack
    /// records are dropped by one rewrite of the pack.
    pub(super) async fn evict_except(
        &self,
        keep: Published<'_>,
        published: u64,
    ) -> Result<(), CacheError> {
        if self.occupancy.admit(published, self.budget) {
            return Ok(());
        }
        let mut residents = self.residents().await?;
        residents.sort_unstable_by_key(|resident| resident.written);
        let mut entries = residents.len();
        let mut bytes: u64 = residents.iter().map(|resident| resident.bytes).sum();
        // bounded: at most the pack's records, within the budget's entries.
        let mut evicted = HashSet::new();
        for resident in residents {
            if entries <= self.budget.max_entries && bytes <= self.budget.max_bytes {
                break;
            }
            if resident.place.is(keep) {
                continue;
            }
            match resident.place {
                Place::File(path) => async_fs_io::remove_if_exists(&path).await?,
                Place::Record(key) => {
                    evicted.insert(key);
                }
            }
            entries -= 1;
            bytes -= resident.bytes;
        }
        if !evicted.is_empty() {
            self.pack.compact(&evicted).await?;
        }
        self.occupancy.reset(entries, bytes);
        Ok(())
    }

    async fn residents(&self) -> Result<Vec<Resident>, CacheError> {
        let mut reader = DirectoryReader::open(&self.directory).await?;
        // bounded: a scan runs whenever occupancy may exceed the budget, so the
        // directory holds at most max_entries entries plus those published
        // concurrently.
        let mut residents = Vec::new();
        while let Some(entry) = reader.next().await? {
            let published = entry.path().extension().is_some_and(|extension| {
                CachePurpose::ALL
                    .iter()
                    .any(|purpose| extension == purpose.extension())
            });
            if entry.kind() != DirectoryEntryKind::File || !published {
                continue;
            }
            let Ok(metadata) = async_fs_io::metadata(entry.path()).await else {
                // A concurrent eviction removed it first.
                continue;
            };
            residents.push(Resident {
                place: Place::File(entry.path().to_owned()),
                bytes: metadata.len(),
                written: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            });
        }
        residents.extend(
            self.pack
                .residents()
                .await?
                .into_iter()
                .map(|record| Resident {
                    place: Place::Record(record.key),
                    bytes: record.bytes,
                    written: record.written,
                }),
        );
        Ok(residents)
    }
}
