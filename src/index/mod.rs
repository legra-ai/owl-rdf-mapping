//! Pluggable subject-grouped triple indexes for whole-graph reverse mapping.
//!
//! A [`QuadIndexWriter`] accepts the quads of one RDF dataset in any order
//! and seals them into a [`QuadIndex`]: a sorted run grouped by
//! (graph, [`PhaseRank`], subject). Plain RDF documents place every triple
//! in the default graph.
//!
//! Callers may plug in their own [`QuadIndex`], but the contract asks for
//! more than subject-clustered storage. An implementation must:
//!
//! - number the entries of each graph densely, `0..entry_count(graph)`, in
//!   index order ([`QuadIndex::entry_count`], [`EntryOrdinal`]);
//! - stream a graph's ordinals in that order ([`QuadIndex::ordinals`]) and
//!   resolve any ordinal back to its entry ([`QuadIndex::entry_at`]);
//! - order subjects by [`PhaseRank`], which it derives from each subject's
//!   `rdf:type` triples, so ontology headers come first;
//! - seek one subject's group ([`QuadIndex::group`]) and stream the
//!   subjects that point at a node ([`QuadIndex::backlinks`]);
//! - name a directory the consumed marks may spill to
//!   ([`QuadIndex::spill_directory`]).
//!
//! In return [`IndexedGraph`] keeps one consumed mark per ordinal and
//! reports every triple no construct used. [`MemoryQuadIndex`] and
//! [`SealedQuadIndex`] are the two implementations provided.
//!
//! A store that can only answer subject, predicate and object lookups
//! should not implement this contract. It implements [`crate::RdfRead`]
//! instead, and [`crate::TrackedGraph`] adds the consumed marks.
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
#[cfg(feature = "format")]
pub(crate) use memory::{KindsOfProperty, UndeclaredUse};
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
