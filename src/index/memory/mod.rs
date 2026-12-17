//! The in-memory index: interned terms and compact sorted keys.
mod entries;
mod index;
mod interner;
mod persist;
mod terms;
mod writer;

pub use entries::{MemoryEntries, MemoryGraphs};
pub use index::MemoryQuadIndex;
pub use writer::MemoryQuadIndexWriter;
