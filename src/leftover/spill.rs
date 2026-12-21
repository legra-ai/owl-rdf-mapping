//! Where a tracked graph keeps what does not fit in memory.
use std::path::{Path, PathBuf};

use sort_governor::SorterHandle;

/// The two places left-over detection spills to.
///
/// The sorts go through `sorter`, the process-wide governor, which bounds
/// their memory and their open files and spills them to its own scratch
/// directory. The scanned triples themselves go to one anonymous file in
/// `directory`, which the operating system removes when the read ends; it
/// grows to about the size of the document and is held open, by one file
/// handle, for the length of the read.
#[derive(Clone)]
pub struct LeftoverSpill {
    sorter: SorterHandle,
    directory: PathBuf,
}

impl LeftoverSpill {
    /// Sort through `sorter` and log scanned triples in `directory`, which
    /// must exist.
    #[must_use]
    pub fn new(sorter: SorterHandle, directory: impl Into<PathBuf>) -> Self {
        Self {
            sorter,
            directory: directory.into(),
        }
    }

    /// The governor of the sorts.
    #[must_use]
    pub const fn sorter(&self) -> &SorterHandle {
        &self.sorter
    }

    /// The directory of the row log.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

impl std::fmt::Debug for LeftoverSpill {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LeftoverSpill")
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}
