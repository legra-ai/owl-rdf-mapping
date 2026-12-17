//! Streams served from an in-memory index.
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use rdf_structural_model::GraphName;

use super::MemoryQuadIndex;
use super::terms::CompactKey;
use crate::index::{IndexCodecError, IndexEntry};

/// Entries of up to three key ranges, materialized one at a time.
#[derive(Debug)]
pub struct MemoryEntries<'a> {
    index: &'a MemoryQuadIndex,
    parts: [&'a [CompactKey]; 3],
    part: usize,
}

impl<'a> MemoryEntries<'a> {
    pub(super) fn new(index: &'a MemoryQuadIndex, parts: [&'a [CompactKey]; 3]) -> Self {
        Self {
            index,
            parts,
            part: 0,
        }
    }
}

impl Iterator for MemoryEntries<'_> {
    type Item = Result<IndexEntry, IndexCodecError>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(part) = self.parts.get_mut(self.part) {
            if let Some((key, rest)) = part.split_first() {
                *part = rest;
                return Some(Ok(self.index.terms().entry(key)));
            }
            self.part += 1;
        }
        None
    }
}

impl Stream for MemoryEntries<'_> {
    type Item = Result<IndexEntry, IndexCodecError>;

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
