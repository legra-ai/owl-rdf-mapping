//! The cache directory: lookup, atomic publication and bounded eviction.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use async_fs_io::{DirectoryEntryKind, DirectoryReader};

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

/// A configurable directory of sealed runs and declaration tables.
///
/// Writers publish an entry by renaming a fully written, synced temporary
/// file onto its key path, so a partially written entry is never visible
/// under a key. Eviction removes the least recently written entries until
/// the directory is within its [`CacheBudget`].
#[derive(Debug, Clone)]
pub struct IndexCache {
    directory: PathBuf,
    budget: CacheBudget,
}

/// One cache file seen during eviction.
struct Resident {
    path: PathBuf,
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
        Ok(Self { directory, budget })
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

    /// Remove the oldest entries until the cache fits its budget, never the
    /// entry at `keep` (one just published and in use). Temporary files of
    /// in-flight writers are left alone.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn evict(&self, keep: &Path) -> Result<(), CacheError> {
        let mut residents = self.residents().await?;
        residents.sort_unstable_by_key(|resident| resident.written);
        let mut entries = residents.len();
        let mut bytes: u64 = residents.iter().map(|resident| resident.bytes).sum();
        for resident in residents {
            if entries <= self.budget.max_entries && bytes <= self.budget.max_bytes {
                break;
            }
            if resident.path == keep {
                continue;
            }
            async_fs_io::remove_if_exists(&resident.path).await?;
            entries -= 1;
            bytes -= resident.bytes;
        }
        Ok(())
    }

    async fn residents(&self) -> Result<Vec<Resident>, CacheError> {
        let mut reader = DirectoryReader::open(&self.directory).await?;
        // bounded: eviction runs after every publication, so the directory holds
        // at most max_entries entries plus those published concurrently.
        let mut residents = Vec::new();
        while let Some(entry) = reader.next().await? {
            let published = entry.path().extension().is_some_and(|extension| {
                [CachePurpose::Index, CachePurpose::Declarations]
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
                path: entry.path().to_owned(),
                bytes: metadata.len(),
                written: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            });
        }
        Ok(residents)
    }
}
