//! Failures of reading a graph through its index.

/// An index-backed graph read failed.
#[derive(Debug, thiserror::Error)]
pub enum IndexedReadError<E> {
    /// The index backend failed.
    #[error("index access failed")]
    Index(#[source] E),
    /// A pattern the index cannot answer by subject seek or full scan.
    ///
    /// The reverse mapping asks only for subject-bound patterns,
    /// `(?, owl:annotatedSource, x)` and the full scan.
    #[error("pattern without a bound subject is not indexed")]
    UnindexedPattern,
    /// More ontology headers than a scan holds; a document has one.
    #[error("graph declares more than {limit} ontologies")]
    TooManyOntologies {
        /// The scan's bound.
        limit: usize,
    },
    /// A stored term exceeds the caller's `max_term_bytes`.
    #[error("a stored term is larger than the {limit} bytes that the axiom may still take")]
    TermTooLarge {
        /// The caller's bound.
        limit: usize,
    },
    /// Keeping or reading the consumed marks failed.
    #[error("consumed marks failed")]
    Marks(#[source] crate::index::MarksError),
}
