//! The sealed in-memory index.
use std::cmp::Ordering;

use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Subject, Term};

use super::entries::{EdgeMatch, MemoryEntries, MemoryGraphs};
use super::terms::{CompactKey, Terms};
use super::writer::MemoryQuadIndexWriter;
use crate::index::{EdgeClass, GraphScope, IndexCodecError, IndexKey, PhaseRank, QuadIndex};

/// A sealed, sorted, deduplicated in-memory index.
///
/// Terms are interned once; entries are compact keys of term ids in
/// [`IndexKey`] order, so a subject's group is found by a hash lookup of the
/// subject and a binary search over integer keys, never by encoding a key.
#[derive(Debug)]
pub struct MemoryQuadIndex {
    terms: Terms,
    // bounded: built by `MemoryQuadIndexWriter` for datasets known to fit in memory.
    keys: Vec<CompactKey>,
}

impl MemoryQuadIndex {
    pub(super) fn new(terms: Terms, keys: Vec<CompactKey>) -> Self {
        Self { terms, keys }
    }

    /// Load keys read from a run file.
    pub(crate) fn from_keys(keys: Vec<IndexKey>) -> Result<Self, IndexCodecError> {
        let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
        for key in keys {
            writer.push_entry(key.entry()?)?;
        }
        writer.finish()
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

    pub(super) fn terms(&self) -> &Terms {
        &self.terms
    }

    /// The keys `order` places in its equal range.
    fn slice(&self, order: impl Fn(&CompactKey) -> Ordering) -> &[CompactKey] {
        let start = self.keys.partition_point(|key| order(key).is_lt());
        let length = self.keys[start..].partition_point(|key| order(key).is_eq());
        &self.keys[start..start + length]
    }
}

impl QuadIndex for MemoryQuadIndex {
    type Error = IndexCodecError;
    type Graphs<'a> = MemoryGraphs<'a>;
    type Entries<'a> = MemoryEntries<'a>;

    async fn graphs(&self) -> Result<Self::Graphs<'_>, Self::Error> {
        Ok(MemoryGraphs::new(self, &self.keys))
    }

    async fn roots(&self, graph: &GraphName) -> Result<Self::Entries<'_>, Self::Error> {
        let Some(graph) = self.terms.graph(graph) else {
            return Ok(MemoryEntries::new(self, [&[]; 3]));
        };
        let keys = self.slice(|key| key.graph.cmp(&graph));
        Ok(MemoryEntries::new(self, [keys, &[], &[]]))
    }

    async fn group(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let mut ranges: [&[CompactKey]; 3] = [&[]; 3];
        let (Some(graph), Some(id)) = (self.terms.graph(graph), self.terms.subject(subject)) else {
            return Ok(MemoryEntries::new(self, ranges));
        };
        for (range, rank) in ranges.iter_mut().zip(PhaseRank::ALL) {
            if rank.admits(subject) {
                *range =
                    self.slice(|key| (key.graph, key.rank, key.subject).cmp(&(graph, rank, id)));
            }
        }
        Ok(MemoryEntries::new(self, ranges))
    }

    async fn outgoing(
        &self,
        graph: &GraphName,
        subject: &Subject,
        predicate: Option<&Iri<String>>,
        object: Option<&Term>,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let mut ranges: [&[CompactKey]; 3] = [&[]; 3];
        let empty = || Ok(MemoryEntries::new(self, [&[]; 3]));
        let (Some(graph), Some(id)) = (self.terms.graph(graph), self.terms.subject(subject)) else {
            return empty();
        };
        let filter = EdgeMatch {
            predicate: match predicate.map(|value| self.terms.predicate(value)) {
                Some(None) => return empty(),
                found => found.flatten(),
            },
            object: match object.map(|value| self.terms.object(value)) {
                Some(None) => return empty(),
                found => found.flatten(),
            },
            outgoing: true,
        };
        let class = predicate.map(EdgeClass::of_predicate);
        for (range, rank) in ranges.iter_mut().zip(PhaseRank::ALL) {
            if !rank.admits(subject) {
                continue;
            }
            *range = match class {
                Some(class) => self.slice(|key| {
                    (key.graph, key.rank, key.subject, key.class).cmp(&(graph, rank, id, class))
                }),
                None => {
                    self.slice(|key| (key.graph, key.rank, key.subject).cmp(&(graph, rank, id)))
                }
            };
        }
        Ok(MemoryEntries::filtered(self, ranges, filter))
    }

    async fn backlinks(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let (Some(graph), Some(id)) = (self.terms.graph(graph), self.terms.subject(subject)) else {
            return Ok(MemoryEntries::new(self, [&[]; 3]));
        };
        let tail = (graph, PhaseRank::Body, id, EdgeClass::AnnotatedBy);
        let keys = self.slice(|key| (key.graph, key.rank, key.subject, key.class).cmp(&tail));
        Ok(MemoryEntries::new(self, [keys, &[], &[]]))
    }
}
