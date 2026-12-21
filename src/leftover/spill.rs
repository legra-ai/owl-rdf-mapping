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
///
/// # Why the directory is a second argument
///
/// A `SorterHandle` cannot say where its scratch directory is, and it is
/// not asked to. The handle is a channel to the governor; the governor
/// hands a private directory to each sort, creates it only when that sort
/// first spills, and removes it when the sort ends. No location it offers
/// both exists before a sort spills and outlives that one sort. The row
/// log is also not a sort: it holds one file open for the whole read,
/// while the governor counts file handles on the promise that each of its
/// own file operations closes its file before it returns. Writing the log
/// into the governor's directory unasked would hide one open file and a
/// document-sized amount of disk from the component that rations both.
/// The caller therefore names the directory, and so decides which disk
/// the log uses and accounts for its one file handle. Passing the
/// directory the governor was spawned with is fine: the log has no name
/// there, so it cannot collide with a sort.
#[derive(Clone)]
pub struct LeftoverSpill {
    sorter: SorterHandle,
    directory: PathBuf,
}

impl LeftoverSpill {
    /// Sort through `sorter` and log scanned triples in `directory`, which
    /// must exist. It may be the directory `sorter` was spawned with; see
    /// the type's documentation for why it is given separately.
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
