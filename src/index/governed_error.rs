//! Failures of the governed, file-backed index.

use super::IndexCodecError;

/// A governed index could not be built, written or read.
#[derive(Debug, thiserror::Error)]
pub enum GovernedIndexError {
    /// The sort governor refused or failed the sort.
    #[error(transparent)]
    Sort(#[from] sort_governor::SorterError),
    /// A filesystem operation failed.
    #[error(transparent)]
    Fs(#[from] async_fs_io::FsError),
    /// Writing the run file failed.
    #[error("writing the index run failed: {0}")]
    Write(std::io::Error),
    /// Reading the run file failed.
    #[error("reading the index run failed: {0}")]
    Read(std::io::Error),
    /// A key failed to encode or decode.
    #[error(transparent)]
    Codec(#[from] IndexCodecError),
    /// The run file is truncated, corrupt or of another format.
    #[error("corrupt index run: {0}")]
    Corrupt(&'static str),
    /// Keys reached the run writer out of order.
    #[error("index keys arrived out of sort order")]
    Unsorted,
}
