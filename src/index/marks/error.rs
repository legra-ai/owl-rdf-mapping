//! Failures of consumed-mark storage.
use async_fs_io::FsError;

/// Failure to keep consumed marks.
#[derive(Debug, thiserror::Error)]
pub enum MarksError {
    /// The spill file failed.
    #[error(transparent)]
    Spill(#[from] FsError),
    /// An ordinal at or past the index's entry count.
    #[error("entry ordinal {ordinal} out of range for {count} entries")]
    OutOfRange {
        /// The ordinal.
        ordinal: u64,
        /// The entry count.
        count: u64,
    },
    /// The index is too large for marks in this address space.
    #[error("{count} entries exceed this platform's mark capacity")]
    TooLarge {
        /// The entry count.
        count: u64,
    },
}
