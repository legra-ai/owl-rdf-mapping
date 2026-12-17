//! Pluggable subject-grouped triple indexes for whole-graph reverse mapping.
//!
//! A [`QuadIndexWriter`] accepts the quads of one RDF dataset in any order
//! and seals them into a [`QuadIndex`]: a sorted run grouped by
//! (graph, [`PhaseRank`], subject) that streams one graph's entries in order
//! and seeks one subject's group within a graph on demand. Plain RDF
//! documents place every triple in the default graph. Callers plug in their own implementation, for
//! example one served straight from subject-clustered storage.
mod contract;
mod edge;
mod entry;
mod error;
mod governed;
mod governed_error;
mod graph;
mod key;
mod marks;
mod memory;
mod ordinal;
mod rank;
pub(crate) mod run;
mod scope;
mod sealed;
mod served;

pub use contract::{QuadIndex, QuadIndexWriter};
pub use edge::{EdgeClass, IndexEdge};
pub use entry::IndexEntry;
pub use error::IndexCodecError;
pub use governed::{GovernedQuadIndexWriter, RunDestination};
pub use governed_error::GovernedIndexError;
pub use graph::{GraphDocumentReader, GraphEntry, IndexedCursor, IndexedGraph, IndexedReadError};
pub use key::{GraphKey, IndexKey, SubjectKey};
pub use marks::{ConsumedMarks, MarksError};
pub use memory::{
    MemoryEntries, MemoryGraphs, MemoryIndexImage, MemoryQuadIndex, MemoryQuadIndexWriter,
};
pub use ordinal::EntryOrdinal;
pub use rank::PhaseRank;
pub use run::IndexFormatVersion;
pub use scope::GraphScope;
pub use sealed::{ResidencyLimit, RunFileIndex, SealedEntries, SealedGraphs, SealedQuadIndex};
pub use served::{ServedEdge, ServedEntry};

#[cfg(test)]
mod tests;
