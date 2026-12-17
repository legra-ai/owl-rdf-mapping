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
mod key;
mod memory;
mod rank;
mod scope;

pub use contract::{QuadIndex, QuadIndexWriter};
pub use edge::{EdgeClass, IndexEdge};
pub use entry::IndexEntry;
pub use error::IndexCodecError;
pub use key::{GraphKey, IndexKey, SubjectKey};
pub use memory::{MemoryEntries, MemoryQuadIndex, MemoryQuadIndexWriter};
pub use rank::PhaseRank;
pub use scope::GraphScope;

#[cfg(test)]
mod tests;
