//! Open read handles of a pack file, reused across reads.
use std::io::SeekFrom;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_fs_io::{AsyncFile, FsError};

/// Read handles of the current pack file, by generation: a compaction
/// replaces the file and starts a new generation, and a handle of an older
/// one is closed instead of reused.
#[derive(Default)]
pub(super) struct Readers {
    generation: AtomicU64,
    // bounded: at most one handle per read in flight at once.
    idle: Mutex<Vec<(u64, AsyncFile)>>,
}

impl std::fmt::Debug for Readers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Readers")
            .field("generation", &self.generation)
            .field("idle", &self.idle().len())
            .finish()
    }
}

impl Readers {
    /// Read `len` bytes at `offset` of the pack at `path` through an idle
    /// handle, opening one when none is idle. `None` when the file ends
    /// first: a record another writer tore.
    pub(super) async fn read_at(
        &self,
        path: &Path,
        offset: u64,
        len: usize,
    ) -> Result<Option<Vec<u8>>, FsError> {
        let generation = self.generation.load(Ordering::Acquire);
        let (opened, mut file) = match self.take() {
            Some(idle) => idle,
            None => (generation, AsyncFile::open(path).await?),
        };
        file.seek(SeekFrom::Start(offset)).await?;
        // bounded: one record section, at most the largest cached entry.
        let mut bytes = vec![0; len];
        match file.read_exact(&mut bytes).await {
            Ok(()) => {}
            Err(error) if error.kind() == Some(std::io::ErrorKind::UnexpectedEof) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
        self.put(opened, file);
        Ok(Some(bytes))
    }

    /// Close every idle handle: the pack file was replaced.
    pub(super) fn replaced(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.idle().clear();
    }

    fn take(&self) -> Option<(u64, AsyncFile)> {
        let generation = self.generation.load(Ordering::Acquire);
        let mut idle = self.idle();
        while let Some((opened, file)) = idle.pop() {
            if opened == generation {
                return Some((opened, file));
            }
        }
        None
    }

    fn put(&self, opened: u64, file: AsyncFile) {
        if opened == self.generation.load(Ordering::Acquire) {
            self.idle().push((opened, file));
        }
    }

    fn idle(&self) -> std::sync::MutexGuard<'_, Vec<(u64, AsyncFile)>> {
        self.idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
