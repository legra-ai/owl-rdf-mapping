//! The sealed in-memory index.
use std::cmp::Ordering;

use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Subject, Term};

use super::annotated::AnnotatedTargets;
use super::entries::{EdgeMatch, MemoryEntries, MemoryGraphs};
use super::groups::SubjectGroups;
use super::interner::TermId;
use super::persist::{ImageReader, ImageWriter, MemoryIndexImage};
use super::terms::{CompactKey, Terms};
use super::writer::MemoryQuadIndexWriter;
use crate::encode::{OWL, iri_ref};
use crate::index::{
    EdgeClass, EntryOrdinal, GraphScope, IndexCodecError, IndexKey, PhaseRank, QuadIndex,
    ServedEntry,
};

/// A sealed, sorted, deduplicated in-memory index.
///
/// Terms are interned once; entries are compact keys of term ids in
/// [`IndexKey`] order, so a subject's group is found by hash lookups of the
/// subject and of its key range, never by encoding a key.
#[derive(Debug)]
pub struct MemoryQuadIndex {
    terms: Terms,
    // bounded: built by `MemoryQuadIndexWriter` for datasets known to fit in memory.
    keys: Vec<CompactKey>,
    seeks: Box<Seeks>,
}

/// What finds keys without a search over all of them.
#[derive(Debug)]
struct Seeks {
    groups: SubjectGroups,
    annotated: AnnotatedTargets,
}

impl MemoryQuadIndex {
    pub(super) fn new(terms: Terms, keys: Vec<CompactKey>) -> Result<Self, IndexCodecError> {
        let groups = SubjectGroups::of(&keys)?;
        let named = ["annotatedSource", "annotatedProperty", "annotatedTarget"]
            .map(|name| terms.predicate(iri_ref(OWL, name)));
        let annotated = AnnotatedTargets::of(&keys, &groups, named);
        Ok(Self {
            terms,
            keys,
            seeks: Box::new(Seeks { groups, annotated }),
        })
    }

    /// Load keys read from a run file.
    pub(crate) fn from_keys(keys: Vec<IndexKey>) -> Result<Self, IndexCodecError> {
        let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
        for key in keys {
            writer.push_entry(key.entry()?)?;
        }
        writer.finish()
    }

    /// The compact binary image of this index: interned terms and sorted
    /// keys under a BLAKE3 digest. [`Self::from_image`] reads it back
    /// without parsing or sorting.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when a term cannot be encoded.
    pub fn to_image(&self) -> Result<MemoryIndexImage, IndexCodecError> {
        let mut image = ImageWriter::new();
        self.terms.write(&mut image)?;
        image.keys(&self.keys);
        Ok(image.finish())
    }

    /// Read an index from its [`Self::to_image`] image.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Decode`] for a torn, altered or foreign
    /// image.
    pub fn from_image(image: &[u8]) -> Result<Self, IndexCodecError> {
        let mut reader = ImageReader::open(image)?;
        let terms = Terms::read(&mut reader)?;
        let keys = reader.keys(&terms)?;
        Self::new(terms, keys)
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

    /// Every key, in order.
    #[cfg(feature = "format")]
    pub(super) fn keys(&self) -> &[CompactKey] {
        &self.keys
    }

    /// The keys of `subject` in `graph`, without the types of a named one.
    #[cfg(feature = "format")]
    pub(super) fn body_of(&self, graph: TermId, subject: TermId) -> &[CompactKey] {
        &self.keys[self.seeks.groups.positions(graph, subject, PhaseRank::Body)]
    }

    /// The key at `position` of the key order.
    pub(super) fn key(&self, position: usize) -> &CompactKey {
        &self.keys[position]
    }

    pub(super) fn terms(&self) -> &Terms {
        &self.terms
    }

    /// The entry at `position` of the key order.
    fn served_at(&self, position: usize) -> ServedEntry<'_> {
        self.terms
            .served(&self.keys[position], EntryOrdinal::new(position as u64))
    }

    /// The position of `key`, a reference into this index's keys.
    pub(super) fn position_of(&self, key: &CompactKey) -> usize {
        let offset = std::ptr::from_ref(key) as usize - self.keys.as_ptr() as usize;
        let position = offset / std::mem::size_of::<CompactKey>();
        debug_assert!(
            std::ptr::eq(&self.keys[position], key),
            "key of another index"
        );
        position
    }

    /// The positions `order` places in its equal range.
    fn positions(&self, order: impl Fn(&CompactKey) -> Ordering) -> std::ops::Range<usize> {
        let start = self.keys.partition_point(|key| order(key).is_lt());
        let length = self.keys[start..].partition_point(|key| order(key).is_eq());
        start..start + length
    }

    /// The keys of `subject` in `graph` at `rank`, narrowed to those
    /// `order` places in its equal range.
    fn group_slice(
        &self,
        graph: TermId,
        subject: TermId,
        rank: PhaseRank,
        order: impl Fn(&CompactKey) -> Ordering,
    ) -> &[CompactKey] {
        let group = &self.keys[self.seeks.groups.positions(graph, subject, rank)];
        let start = group.partition_point(|key| order(key).is_lt());
        let length = group[start..].partition_point(|key| order(key).is_eq());
        &group[start..start + length]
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

    fn entry_count(&self) -> u64 {
        self.keys.len() as u64
    }

    async fn ordinals(&self, graph: &GraphName) -> Result<std::ops::Range<u64>, Self::Error> {
        let positions = match self.terms.graph(graph) {
            Some(graph) => self.positions(|key| key.graph.cmp(&graph)),
            None => 0..0,
        };
        Ok(positions.start as u64..positions.end as u64)
    }

    async fn entry_at(
        &self,
        ordinal: EntryOrdinal,
    ) -> Result<Option<ServedEntry<'_>>, Self::Error> {
        Ok(usize::try_from(ordinal.get())
            .ok()
            .filter(|position| *position < self.keys.len())
            .map(|position| self.served_at(position)))
    }

    fn spill_directory(&self) -> Option<&std::path::Path> {
        None
    }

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
                *range = &self.keys[self.seeks.groups.positions(graph, id, rank)];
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
            graph: None,
        };
        let class = predicate.map(EdgeClass::of_predicate);
        for (range, rank) in ranges.iter_mut().zip(PhaseRank::ALL) {
            if !rank.admits(subject) {
                continue;
            }
            *range = match class {
                Some(class) => self.group_slice(graph, id, rank, |key| key.class.cmp(&class)),
                None => &self.keys[self.seeks.groups.positions(graph, id, rank)],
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
        let keys = self.group_slice(graph, id, PhaseRank::Body, |key| {
            key.class.cmp(&EdgeClass::AnnotatedBy)
        });
        Ok(MemoryEntries::new(self, [keys, &[], &[]]))
    }

    async fn annotations_of(
        &self,
        graph: &GraphName,
        source: &Subject,
        target: &Term,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        let (Some(graph), Some(source)) = (self.terms.graph(graph), self.terms.subject(source))
        else {
            return Ok(MemoryEntries::new(self, [&[]; 3]));
        };
        let found = self
            .seeks
            .annotated
            .of_triple(source, self.terms.object(target));
        Ok(MemoryEntries::annotated(self, graph, found))
    }
}
