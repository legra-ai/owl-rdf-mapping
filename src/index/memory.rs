//! The in-memory reference index.
use std::sync::OnceLock;

use futures_util::stream::{self, Iter};
use rdf_structural_model::{GraphName, Quad, Subject};

use super::{
    GraphKey, GraphScope, IndexCodecError, IndexEntry, IndexKey, PhaseRank, QuadIndex,
    QuadIndexWriter, SubjectKey,
};

/// Collects keys in memory and sorts them when sealed.
///
/// Use it for graphs known to be small and in tests; the governed index
/// spills to disk instead.
#[derive(Debug, Default)]
pub struct MemoryQuadIndexWriter {
    scope: GraphScope,
    // bounded: the caller selects this writer only for datasets known to fit in memory.
    keys: Vec<IndexKey>,
}

impl MemoryQuadIndexWriter {
    /// An empty writer placing quads by `scope`.
    #[must_use]
    pub fn new(scope: GraphScope) -> Self {
        Self {
            scope,
            keys: Vec::new(),
        }
    }
}

impl QuadIndexWriter for MemoryQuadIndexWriter {
    type Error = IndexCodecError;
    type Index = MemoryQuadIndex;

    async fn insert(&mut self, quad: Quad) -> Result<(), Self::Error> {
        let (triple, graph) = quad.into_parts();
        let (own, backlink) = IndexEntry::of(Quad::new(triple, self.scope.place(graph)));
        self.keys.push(IndexKey::of(&own)?);
        if let Some(backlink) = backlink {
            self.keys.push(IndexKey::of(&backlink)?);
        }
        Ok(())
    }

    async fn seal(mut self) -> Result<Self::Index, Self::Error> {
        self.keys.sort_unstable();
        self.keys.dedup();
        Ok(MemoryQuadIndex::from_sorted(self.keys))
    }
}

/// A sealed, sorted, deduplicated in-memory index.
///
/// Every key is decoded once, on the first read: a reverse mapping reads
/// the same subject group many times, and serving the decoded entry spares
/// it a decode (and an IRI parse) per read. An index only built and
/// dropped decodes nothing.
#[derive(Debug)]
pub struct MemoryQuadIndex {
    // bounded: built by `MemoryQuadIndexWriter` for datasets known to fit in
    // memory; `entries[i]` is `keys[i]` decoded.
    keys: Vec<IndexKey>,
    entries: OnceLock<Result<Vec<IndexEntry>, IndexCodecError>>,
}

impl MemoryQuadIndex {
    /// Wrap keys already sorted and deduplicated.
    pub(crate) fn from_sorted(keys: Vec<IndexKey>) -> Self {
        debug_assert!(keys.is_sorted_by(|left, right| left < right));
        Self {
            keys,
            entries: OnceLock::new(),
        }
    }

    /// Every entry decoded, decoding them on the first call.
    fn decoded(&self) -> Result<&[IndexEntry], IndexCodecError> {
        self.entries
            .get_or_init(|| self.keys.iter().map(IndexKey::entry).collect())
            .as_deref()
            .map_err(Clone::clone)
    }

    /// Number of stored entries, backlinks included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the index holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The decoded entries whose keys `order` places in its equal range.
    fn slice(
        &self,
        order: impl Fn(&IndexKey) -> std::cmp::Ordering,
    ) -> Result<&[IndexEntry], IndexCodecError> {
        let start = self.keys.partition_point(|key| order(key).is_lt());
        let length = self.keys[start..].partition_point(|key| order(key).is_eq());
        Ok(&self.decoded()?[start..start + length])
    }
}

/// Stream of entries cloned from the decoded index.
pub type MemoryEntries<'a> = Iter<
    std::iter::Map<
        std::iter::Flatten<std::array::IntoIter<&'a [IndexEntry], 3>>,
        fn(&'a IndexEntry) -> Result<IndexEntry, IndexCodecError>,
    >,
>;

/// Stream of distinct graph names.
pub type MemoryGraphs = Iter<std::vec::IntoIter<Result<GraphName, IndexCodecError>>>;

impl QuadIndex for MemoryQuadIndex {
    type Error = IndexCodecError;
    type Graphs<'a> = MemoryGraphs;
    type Entries<'a> = MemoryEntries<'a>;

    async fn graphs(&self) -> Result<Self::Graphs<'_>, Self::Error> {
        // bounded: one entry per distinct graph of an in-memory dataset.
        let mut names: Vec<&GraphKey> = self.keys.iter().map(IndexKey::graph).collect();
        names.dedup();
        Ok(stream::iter(
            names.into_iter().map(GraphKey::graph).collect::<Vec<_>>(),
        ))
    }

    async fn roots(&self, graph: &GraphName) -> Result<Self::Entries<'_>, Self::Error> {
        let graph = GraphKey::of(graph)?;
        Ok(entries([
            self.slice(|key| key.cmp_graph(&graph))?,
            &[],
            &[],
        ]))
    }

    async fn group(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let graph = GraphKey::of(graph)?;
        let key = SubjectKey::of(subject)?;
        let mut ranges: [&[IndexEntry]; 3] = [&[]; 3];
        for (range, rank) in ranges.iter_mut().zip(PhaseRank::ALL) {
            if rank.admits(subject) {
                *range = self.slice(|entry| entry.cmp_group(&graph, rank, &key))?;
            }
        }
        Ok(entries(ranges))
    }
}

fn entries(parts: [&[IndexEntry]; 3]) -> MemoryEntries<'_> {
    let serve: fn(&IndexEntry) -> Result<IndexEntry, IndexCodecError> = |entry| Ok(entry.clone());
    stream::iter(parts.into_iter().flatten().map(serve))
}
