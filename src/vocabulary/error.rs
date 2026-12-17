//! Vocabulary table persistence failures.

/// A vocabulary table could not be stored or loaded.
#[derive(Debug, thiserror::Error)]
pub enum VocabularyError {
    /// A filesystem operation failed.
    #[error(transparent)]
    Fs(#[from] async_fs_io::FsError),
    /// Writing the table failed.
    #[error("writing the vocabulary table failed: {0}")]
    Write(std::io::Error),
    /// Reading the table failed.
    #[error("reading the vocabulary table failed: {0}")]
    Read(std::io::Error),
    /// The stored table is truncated, corrupt or of another format.
    #[error("corrupt vocabulary table: {0}")]
    Corrupt(&'static str),
}
