//! The in-memory index: interned terms and compact sorted keys.
mod annotated;
mod codec;
mod encoded;
mod entries;
mod groups;
mod index;
mod interner;
mod persist;
mod terms;
mod writer;

pub use entries::{MemoryEntries, MemoryGraphs};
pub use index::MemoryQuadIndex;
pub use persist::MemoryIndexImage;
pub use writer::MemoryQuadIndexWriter;
