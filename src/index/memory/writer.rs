//! Collects quads into interned compact keys.
use rdf_structural_model::Quad;

use super::MemoryQuadIndex;
use super::persist::MemoryIndexImage;
use super::terms::{CompactKey, Terms};
use crate::index::{GraphScope, IndexCodecError, IndexEntry, QuadIndexWriter};

/// Interns quads in memory and sorts their compact keys when sealed.
///
/// Every distinct term is stored once and every entry is a fixed-size key
/// of term ids. Use it for graphs known to fit in memory; the governed
/// index spills to disk instead.
#[derive(Debug, Default)]
pub struct MemoryQuadIndexWriter {
    scope: GraphScope,
    terms: Terms,
    // bounded: the caller selects this writer only for datasets known to fit in memory.
    keys: Vec<CompactKey>,
}

impl MemoryQuadIndexWriter {
    /// An empty writer placing quads by `scope`.
    #[must_use]
    pub fn new(scope: GraphScope) -> Self {
        Self {
            scope,
            ..Self::default()
        }
    }

    /// Add one quad without awaiting: the in-memory writer never waits.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] past 2^32 distinct terms.
    pub fn push(&mut self, quad: Quad) -> Result<(), IndexCodecError> {
        let (triple, graph) = quad.into_parts();
        let (own, backlink) = IndexEntry::of(Quad::new(triple, self.scope.place(graph)));
        self.push_entry(own)?;
        if let Some(backlink) = backlink {
            self.push_entry(backlink)?;
        }
        Ok(())
    }

    /// Add one already-ranked entry.
    pub(super) fn push_entry(&mut self, entry: IndexEntry) -> Result<(), IndexCodecError> {
        let key = self.terms.key(entry)?;
        self.keys.push(key);
        Ok(())
    }

    /// The image [`Self::finish`] and [`MemoryQuadIndex::to_image`] would
    /// produce, written without building the sealed index: each term is
    /// encoded once, and no lookup table is rebuilt. Use it when the index
    /// is only published, not read.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when a term cannot be encoded.
    pub fn into_image(mut self) -> Result<MemoryIndexImage, IndexCodecError> {
        self.terms.image(&mut self.keys)
    }

    /// Sort, deduplicate and seal without awaiting.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when a term cannot be encoded for
    /// ordering.
    pub fn finish(mut self) -> Result<MemoryQuadIndex, IndexCodecError> {
        self.terms.seal(&mut self.keys)?;
        self.keys.shrink_to_fit();
        Ok(MemoryQuadIndex::new(self.terms, self.keys))
    }
}

impl QuadIndexWriter for MemoryQuadIndexWriter {
    type Error = IndexCodecError;
    type Index = MemoryQuadIndex;

    async fn insert(&mut self, quad: Quad) -> Result<(), Self::Error> {
        self.push(quad)
    }

    async fn seal(self) -> Result<Self::Index, Self::Error> {
        self.finish()
    }
}
