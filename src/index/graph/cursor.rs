//! A lazy cursor over the index entries matching one pattern.
use futures_util::StreamExt;
use rdf_structural_model::{Subject, Term, Triple};

use super::IndexedReadError;
use super::consumption::Consumption;
use super::scan::HeaderFirstScan;
use super::unconsumed::UnconsumedScan;
use crate::TripleCursor;
use crate::bounded::{blank_bytes, literal_bytes};
use crate::index::{IndexEdge, IndexEntry, QuadIndex};

/// Which stored edges a cursor reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EdgeFilter {
    /// The subject's own outgoing edges.
    Outgoing,
    /// Reification descriptors naming the subject as annotated source.
    Backlinks,
}

/// Where a cursor's entries come from.
pub(super) enum EntrySource<'a, I: QuadIndex + 'a> {
    /// One seek or range stream.
    Stream(I::Entries<'a>),
    /// The header-first full scan of a graph.
    Scan(Box<HeaderFirstScan<'a, I>>),
    /// The entries left unconsumed by a reverse mapping.
    Unconsumed(Box<UnconsumedScan<'a, I>>),
}

impl<'a, I: QuadIndex + 'a> EntrySource<'a, I> {
    async fn next(&mut self) -> Result<Option<IndexEntry>, IndexedReadError<I::Error>> {
        match self {
            Self::Stream(stream) => stream
                .next()
                .await
                .transpose()
                .map_err(IndexedReadError::Index),
            Self::Scan(scan) => scan.next().await,
            Self::Unconsumed(scan) => scan.next().await,
        }
    }
}

/// Rows of one [`crate::Pattern`] pulled one entry at a time.
///
/// The index seek answers the pattern exactly (`QuadIndex::outgoing`,
/// `QuadIndex::backlinks` or the full scan), so the cursor keeps no copy of
/// it and checks only the term bound.
pub struct IndexedCursor<'a, I: QuadIndex + 'a> {
    entries: EntrySource<'a, I>,
    filter: EdgeFilter,
    max_term_bytes: usize,
    consumption: &'a Consumption,
}

impl<'a, I: QuadIndex + 'a> IndexedCursor<'a, I> {
    pub(super) fn new(
        entries: EntrySource<'a, I>,
        filter: EdgeFilter,
        max_term_bytes: usize,
        consumption: &'a Consumption,
    ) -> Self {
        Self {
            entries,
            filter,
            max_term_bytes,
            consumption,
        }
    }

    /// Note that the row of the entry at `ordinal` was served.
    fn serve(&self, ordinal: Option<crate::index::EntryOrdinal>) {
        let Some(ordinal) = ordinal else { return };
        match self.entries {
            EntrySource::Scan(_) => self.consumption.scanned(ordinal),
            EntrySource::Stream(_) => self.consumption.served(ordinal),
            EntrySource::Unconsumed(_) => {}
        }
    }

    fn row(&self, entry: IndexEntry) -> Option<Triple> {
        match (self.filter, entry.edge()) {
            (EdgeFilter::Outgoing, IndexEdge::Outgoing { .. }) => entry.into_graph_triple(),
            (EdgeFilter::Backlinks, IndexEdge::AnnotatedBy(_)) => Some(entry.triple()),
            _ => None,
        }
    }

    /// Every term within `max_term_bytes`, measured as the mapper's budget
    /// measures it; a triple term is left for the mapper to refuse.
    fn within_bound(&self, row: &Triple) -> bool {
        let measure = |bytes: Result<usize, crate::MappingError>| bytes.unwrap_or(usize::MAX);
        let subject = match row.subject() {
            Subject::Iri(value) => value.as_str().len(),
            Subject::BlankNode(value) => measure(blank_bytes(value)),
            Subject::Extension(never) => match *never {},
        };
        let object = match row.object() {
            Term::Iri(value) => value.as_str().len(),
            Term::BlankNode(value) => measure(blank_bytes(value)),
            Term::Literal(literal) => measure(literal_bytes(literal)),
            Term::Triple(_) => 0,
            Term::Extension(never) => match *never {},
        };
        [subject, row.predicate().as_str().len(), object]
            .iter()
            .all(|bytes| *bytes <= self.max_term_bytes)
    }
}

impl<'a, I: QuadIndex + 'a> TripleCursor for IndexedCursor<'a, I> {
    type Error = IndexedReadError<I::Error>;

    async fn next(&mut self) -> Result<Option<Triple>, Self::Error> {
        while let Some(entry) = self.entries.next().await? {
            let ordinal = entry.ordinal();
            let Some(row) = self.row(entry) else {
                continue;
            };
            if !self.within_bound(&row) {
                return Err(IndexedReadError::TermTooLarge {
                    limit: self.max_term_bytes,
                });
            }
            self.serve(ordinal);
            return Ok(Some(row));
        }
        Ok(None)
    }
}
