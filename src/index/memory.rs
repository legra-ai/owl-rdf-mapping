//! The in-memory reference index.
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
        Ok(MemoryQuadIndex { keys: self.keys })
    }
}

/// A sealed, sorted, deduplicated in-memory index.
#[derive(Debug)]
pub struct MemoryQuadIndex {
    // bounded: built by `MemoryQuadIndexWriter` for datasets known to fit in memory.
    keys: Vec<IndexKey>,
}

impl MemoryQuadIndex {
    /// Wrap keys already sorted and deduplicated.
    pub(crate) fn from_sorted(keys: Vec<IndexKey>) -> Self {
        debug_assert!(keys.is_sorted_by(|left, right| left < right));
        Self { keys }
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

    fn slice(&self, order: impl Fn(&IndexKey) -> std::cmp::Ordering) -> &[IndexKey] {
        let start = self.keys.partition_point(|key| order(key).is_lt());
        let tail = &self.keys[start..];
        &tail[..tail.partition_point(|key| order(key).is_eq())]
    }
}

/// Decoding stream over borrowed keys.
pub type MemoryEntries<'a> = Iter<
    std::iter::Map<
        std::iter::Flatten<std::array::IntoIter<&'a [IndexKey], 2>>,
        fn(&'a IndexKey) -> Result<IndexEntry, IndexCodecError>,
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
        Ok(entries([self.slice(|key| key.cmp_graph(&graph)), &[]]))
    }

    async fn group(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let graph = GraphKey::of(graph)?;
        let key = SubjectKey::of(subject)?;
        let [typing, body] = PhaseRank::ALL.map(|rank| {
            if rank.admits(subject) {
                self.slice(|entry| entry.cmp_group(&graph, rank, &key))
            } else {
                &[]
            }
        });
        Ok(entries([typing, body]))
    }
}

fn entries(parts: [&[IndexKey]; 2]) -> MemoryEntries<'_> {
    let decode: fn(&IndexKey) -> Result<IndexEntry, IndexCodecError> = IndexKey::entry;
    stream::iter(parts.into_iter().flatten().map(decode))
}
