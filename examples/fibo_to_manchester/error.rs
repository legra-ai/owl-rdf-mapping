//! Failures of a conversion run.
use std::path::PathBuf;

/// A run failed before producing its report.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// A required argument is missing or wrong.
    #[error("usage: fibo_to_manchester <fibo-dir> <out-dir> <cache-dir> [--horned] (missing {0})")]
    Usage(&'static str),
    /// The cache directory could not be opened.
    #[error(transparent)]
    Cache(#[from] owl_rdf_mapping::cache::CacheError),
    /// A filesystem operation failed.
    #[error(transparent)]
    Fs(#[from] async_fs_io::FsError),
    /// A document could not be read as RDF/XML.
    #[error("{path}: RDF/XML: {source}")]
    Parse {
        /// The document.
        path: PathBuf,
        /// The reader failure.
        source: rdf_xml_codec::Error,
    },
    /// The index cache failed.
    #[error("{path}: {source}")]
    Index {
        /// The document.
        path: PathBuf,
        /// The cache or index failure.
        source: Box<owl_rdf_mapping::cache::CachedIndexError<RunError>>,
    },
    /// The in-memory index cache failed.
    #[error("{path}: {source}")]
    MemoryCache {
        /// The document.
        path: PathBuf,
        /// The cache or image failure.
        source: Box<owl_rdf_mapping::cache::CachedMemoryIndexError<RunError>>,
    },
    /// Interning a document into its in-memory index failed.
    #[error("{path}: in-memory index: {source}")]
    MemoryIndex {
        /// The document.
        path: PathBuf,
        /// The index failure.
        source: owl_rdf_mapping::index::IndexCodecError,
    },
    /// The vocabulary cache failed.
    #[error("{path}: vocabulary: {message}")]
    Vocabulary {
        /// The document.
        path: PathBuf,
        /// The failure.
        message: String,
    },
    /// Reading the indexed graph failed.
    #[error("{path}: reverse mapping: {message}")]
    Mapping {
        /// The document.
        path: PathBuf,
        /// The failure.
        message: String,
    },
    /// Writing Manchester syntax failed.
    #[error("{path}: Manchester output: {message}")]
    Write {
        /// The document.
        path: PathBuf,
        /// The failure.
        message: String,
    },
    /// horned-owl failed.
    #[error("{path}: horned-owl: {message}")]
    Horned {
        /// The document.
        path: PathBuf,
        /// The failure.
        message: String,
    },
    /// A conversion task panicked or was cancelled.
    #[error("conversion task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
    /// A conversion worker thread panicked.
    #[error("a conversion worker panicked")]
    WorkerPanicked,
    /// The sort governor refused the run.
    #[error(transparent)]
    Sort(#[from] sort_governor::SorterError),
    /// The governed index failed.
    #[error(transparent)]
    GovernedIndex(#[from] owl_rdf_mapping::index::GovernedIndexError),
}
