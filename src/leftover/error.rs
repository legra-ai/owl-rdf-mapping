//! Failures of reading a graph with spill-backed consumption tracking.
use crate::index::IndexCodecError;

/// A read through a [`super::TrackedGraph`] failed.
#[derive(Debug, thiserror::Error)]
pub enum TrackedReadError<E> {
    /// The wrapped graph failed.
    #[error("RDF access failed")]
    Graph(#[source] E),
    /// The sort governor refused or failed a sort or its spill, including
    /// its typed memory-budget refusal.
    #[error(transparent)]
    Sort(#[from] sort_governor::SorterError),
    /// The file of the log of scanned triples could not be created,
    /// written, read or removed. Another failure of the log, such as a
    /// file that was changed, is a [`Self::Sort`].
    #[error(transparent)]
    RowLog(#[from] async_fs_io::FsError),
    /// A triple could not be encoded for its identity, or a logged triple
    /// could not be decoded.
    #[error(transparent)]
    Codec(#[from] IndexCodecError),
    /// One left-over row is larger than the whole window budget.
    #[error("left-over row needs {needed} bytes, over the window budget of {budget} bytes")]
    WindowBudget {
        /// Bytes the row retains.
        needed: usize,
        /// The configured [`super::LeftoverBudget::window_bytes`].
        budget: usize,
    },
    /// The left-over triples were asked for before the document scan
    /// reached its end: what was never scanned cannot be judged.
    #[error("left-over triples requested before the document scan ended")]
    ScanIncomplete,
    /// A second document scan was opened: a tracked graph follows one
    /// whole-document read.
    #[error("a tracked graph serves one document scan")]
    ScanRepeated,
    /// A pass over the left-over triples was opened before the previous
    /// pass was read to its end, or a cursor of an earlier pass was read
    /// after a later pass opened.
    #[error("a pass over the left-over triples was not read to its end")]
    PassIncomplete,
    /// The caller cancelled while the left-over triples were computed.
    #[error("left-over detection cancelled")]
    Cancelled,
}

impl<E> TrackedReadError<E> {
    /// The log of scanned triples failed with `error`.
    pub(super) fn row_log(error: sort_governor::SorterError) -> Self {
        match error {
            sort_governor::SorterError::Io(error) => Self::RowLog(error),
            error => Self::Sort(error),
        }
    }
}
