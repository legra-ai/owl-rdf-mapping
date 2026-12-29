//! Streams served from an in-memory index.
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use rdf_structural_model::GraphName;

use super::MemoryQuadIndex;
use super::annotated::AnnotatedTarget;
use super::interner::TermId;
use super::terms::CompactKey;
use crate::index::{EdgeClass, EntryOrdinal, IndexCodecError, ServedEntry};

/// Which keys of a range a stream serves, judged on ids before an entry
/// is materialized.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EdgeMatch {
    /// Only outgoing edges with this predicate.
    pub(super) predicate: Option<TermId>,
    /// Only outgoing edges with this object.
    pub(super) object: Option<TermId>,
    /// Only outgoing edges, no backlinks.
    pub(super) outgoing: bool,
    /// Only entries of this graph.
    pub(super) graph: Option<TermId>,
}

impl EdgeMatch {
    fn admits(&self, key: &CompactKey) -> bool {
        (!self.outgoing || key.class != EdgeClass::AnnotatedBy)
            && self.predicate.is_none_or(|id| key.first == id)
            && self.object.is_none_or(|id| key.second == id)
            && self.graph.is_none_or(|id| key.graph == id)
    }
}

/// Entries of up to three key ranges, materialized one at a time.
#[derive(Debug)]
pub struct MemoryEntries<'a> {
    index: &'a MemoryQuadIndex,
    parts: [&'a [CompactKey]; 3],
    part: usize,
    filter: EdgeMatch,
    /// Single backlinks after the ranges, of the one graph `filter` names.
    backlinks: [&'a [AnnotatedTarget]; 2],
}

impl<'a> MemoryEntries<'a> {
    pub(super) fn new(index: &'a MemoryQuadIndex, parts: [&'a [CompactKey]; 3]) -> Self {
        Self::filtered(index, parts, EdgeMatch::default())
    }

    pub(super) fn filtered(
        index: &'a MemoryQuadIndex,
        parts: [&'a [CompactKey]; 3],
        filter: EdgeMatch,
    ) -> Self {
        Self {
            index,
            parts,
            part: 0,
            filter,
            backlinks: [&[]; 2],
        }
    }

    /// The `backlinks` that lie in `graph`.
    pub(super) fn annotated(
        index: &'a MemoryQuadIndex,
        graph: TermId,
        backlinks: [&'a [AnnotatedTarget]; 2],
    ) -> Self {
        let filter = EdgeMatch {
            graph: Some(graph),
            ..EdgeMatch::default()
        };
        Self {
            backlinks,
            ..Self::filtered(index, [&[]; 3], filter)
        }
    }

    fn served(&self, key: &'a CompactKey) -> ServedEntry<'a> {
        let ordinal = EntryOrdinal::new(self.index.position_of(key) as u64);
        self.index.terms().served(key, ordinal)
    }

    fn next_backlink(&mut self) -> Option<&'a CompactKey> {
        for rows in &mut self.backlinks {
            while let Some((row, rest)) = rows.split_first() {
                *rows = rest;
                let key = self.index.key(row.position());
                if self.filter.admits(key) {
                    return Some(key);
                }
            }
        }
        None
    }
}

impl<'a> Iterator for MemoryEntries<'a> {
    type Item = Result<ServedEntry<'a>, IndexCodecError>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(part) = self.parts.get_mut(self.part) {
            if let Some((key, rest)) = part.split_first() {
                *part = rest;
                if self.filter.admits(key) {
                    return Some(Ok(self.served(key)));
                }
                continue;
            }
            self.part += 1;
        }
        self.next_backlink().map(|key| Ok(self.served(key)))
    }
}

impl<'a> Stream for MemoryEntries<'a> {
    type Item = Result<ServedEntry<'a>, IndexCodecError>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(Iterator::next(&mut *self))
    }
}

/// The distinct graph names of an in-memory index, in key order.
#[derive(Debug)]
pub struct MemoryGraphs<'a> {
    index: &'a MemoryQuadIndex,
    keys: &'a [CompactKey],
}

impl<'a> MemoryGraphs<'a> {
    pub(super) fn new(index: &'a MemoryQuadIndex, keys: &'a [CompactKey]) -> Self {
        Self { index, keys }
    }
}

impl Stream for MemoryGraphs<'_> {
    type Item = Result<GraphName, IndexCodecError>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(first) = self.keys.first().map(|key| key.graph) else {
            return Poll::Ready(None);
        };
        let end = self.keys.partition_point(|key| key.graph == first);
        self.keys = &self.keys[end..];
        Poll::Ready(Some(Ok(self.index.terms().graph_name(first).clone())))
    }
}
