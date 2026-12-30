//! Where a tracked graph keeps what does not fit in memory.
use std::path::{Path, PathBuf};

use sort_governor::SorterHandle;

/// The two places left-over detection spills to.
///
/// The sorts go through `sorter`, the process-wide governor, which bounds
/// their memory and their open files and spills them to its own scratch
/// directory. The scanned triples themselves go to one file in a private
/// directory of its own below `directory`; it grows to about the size of
/// the document, and a document of less than 256 KiB has none.
///
/// All these files are encrypted with a key that exists only in the memory
/// of this process, and each record is checked when it is read. They are
/// removed when the read ends: by [`super::TrackedGraph::close`] before it
/// returns, otherwise by a task after the graph is dropped. A process that
/// is killed can leave an encrypted temporary file behind, which can be
/// deleted.
///
/// # Why the directory is a second argument
///
/// A `SorterHandle` cannot say where its scratch directory is, and it is
/// not asked to: the governor hands a private directory to each sort and
/// removes it when that sort ends. The row log is not a sort, and its size
/// is that of the document. The caller therefore names the directory, and
/// so decides which disk the log uses. Passing the directory the governor
/// was spawned with is fine: the log's directory has a random name, so it
/// cannot collide with a sort.
#[derive(Clone)]
pub struct LeftoverSpill {
    sorter: SorterHandle,
    directory: PathBuf,
}

impl LeftoverSpill {
    /// Sort through `sorter` and log scanned triples below `directory`,
    /// which is created when it does not exist. It may be the directory
    /// `sorter` was spawned with; see the type's documentation for why it is
    /// given separately.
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

    /// The directory the row log's own directory is created in.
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
