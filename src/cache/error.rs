//! Cache failures.

/// The cache could not fingerprint an input or manage its directory.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// A filesystem operation failed.
    #[error(transparent)]
    Fs(#[from] async_fs_io::FsError),
    /// The cache budget admits no entry.
    #[error("cache budget must admit at least one entry")]
    EmptyBudget,
}
