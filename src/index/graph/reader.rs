//! Graph-scoped pattern queries answered by index seeks.
use crate::encode::name;
use rdf_structural_model::{GraphName, Subject, Term};
use tokio::sync::Mutex;

use super::consumption::Consumption;
use super::cursor::{EdgeFilter, EntrySource};
use super::scan::HeaderFirstScan;
use super::unconsumed::UnconsumedScan;
use super::{IndexedCursor, IndexedReadError};
use crate::encode::OWL;
use crate::index::{ConsumedMarks, EntryOrdinal, QuadIndex};
use crate::{CancellationToken, Complete, ConsumptionRead, Pattern, RdfRead};

/// One graph of an index, readable by the reverse mapping.
///
/// A subject-bound pattern seeks the subject's group; `(?,
/// owl:annotatedSource, x)` seeks the backlinks stored under `x`; the empty
/// pattern scans the graph with each ontology header group first, then in
/// index order (named typing, then one subject group after another). Any other pattern is refused with
/// [`IndexedReadError::UnindexedPattern`] rather than answered by a scan.
///
/// The graph keeps one consumed mark per index entry: each served row
/// carries its entry's ordinal, the rows an item's decode was served are
/// marked when it ends ([`ConsumptionRead::end_consumption`]), and
/// [`ConsumptionRead::unconsumed`] walks the marks once to stream the triples left
/// unmarked.
#[derive(Debug)]
pub struct IndexedGraph<'a, I> {
    index: &'a I,
    graph: GraphName,
    /// Created at the first mark.
    marks: Mutex<Option<ConsumedMarks>>,
    consumption: Consumption,
}

impl<'a, I: QuadIndex> IndexedGraph<'a, I> {
    /// Read `graph` of `index`.
    #[must_use]
    pub fn new(index: &'a I, graph: GraphName) -> Self {
        Self {
            index,
            graph,
            marks: Mutex::new(None),
            consumption: Consumption::default(),
        }
    }

    /// The graph read.
    #[must_use]
    pub fn graph(&self) -> &GraphName {
        &self.graph
    }

    /// The node that an `owl:annotatedSource` edge points at.
    fn source(object: &Term) -> Result<Subject, IndexedReadError<I::Error>> {
        match object {
            Term::Iri(value) => Ok(Subject::Iri(value.clone())),
            Term::BlankNode(value) => Ok(Subject::BlankNode(value.clone())),
            _ => Err(IndexedReadError::UnindexedPattern),
        }
    }

    /// Mark the entries at `ordinals` consumed, opening the marks first.
    async fn mark(&self, ordinals: &[EntryOrdinal]) -> Result<(), IndexedReadError<I::Error>> {
        let mut marks = self.marks.lock().await;
        if marks.is_none() {
            let opened =
                ConsumedMarks::open(self.index.entry_count(), self.index.spill_directory()).await;
            *marks = Some(opened.map_err(IndexedReadError::Marks)?);
        }
        let marks = marks.as_mut().expect("opened above");
        for ordinal in ordinals {
            marks
                .mark(*ordinal)
                .await
                .map_err(IndexedReadError::Marks)?;
        }
        Ok(())
    }
}

impl<I: QuadIndex> RdfRead for IndexedGraph<'_, I> {
    type Error = IndexedReadError<I::Error>;
    type Cursor<'b>
        = IndexedCursor<'b, I>
    where
        Self: 'b;

    async fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let (entries, filter) = match (pattern.subject, pattern.predicate, pattern.object) {
            (None, None, None) => {
                let scan = Box::new(HeaderFirstScan::new(self.index, self.graph.clone()));
                let source = EntrySource::Scan(scan);
                return Ok(IndexedCursor::new(
                    source,
                    EdgeFilter::Outgoing,
                    max_term_bytes,
                    &self.consumption,
                ));
            }
            (Some(subject), predicate, object) => (
                self.index
                    .outgoing(&self.graph, subject, predicate, object)
                    .await,
                EdgeFilter::Outgoing,
            ),
            (None, Some(predicate), Some(object)) if predicate == name(OWL, "annotatedSource") => {
                let source = Self::source(object)?;
                (
                    self.index.backlinks(&self.graph, &source).await,
                    EdgeFilter::Backlinks,
                )
            }
            _ => return Err(IndexedReadError::UnindexedPattern),
        };
        let entries = EntrySource::Stream(entries.map_err(IndexedReadError::Index)?);
        Ok(IndexedCursor::new(
            entries,
            filter,
            max_term_bytes,
            &self.consumption,
        ))
    }

    async fn annotations_of(
        &self,
        source: &Term,
        target: &Term,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let source = Self::source(source)?;
        let entries = self
            .index
            .annotations_of(&self.graph, &source, target)
            .await
            .map_err(IndexedReadError::Index)?;
        Ok(IndexedCursor::new(
            EntrySource::Stream(entries),
            EdgeFilter::Backlinks,
            max_term_bytes,
            &self.consumption,
        ))
    }

    /// The full scan streams every ontology group first.
    fn scans_ontologies_first(&self) -> bool {
        true
    }
}

impl<I: QuadIndex> ConsumptionRead for IndexedGraph<'_, I> {
    type Coverage = Complete;

    async fn scan(&self, max_term_bytes: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        self.query(Pattern::default(), max_term_bytes).await
    }

    fn begin_consumption(&self) {
        self.consumption.begin();
    }

    async fn end_consumption(&self, consumed: bool) -> Result<(), Self::Error> {
        let recorded = self.consumption.end();
        if consumed {
            self.mark(&recorded).await?;
        }
        Ok(())
    }

    fn recorded(&self) -> usize {
        self.consumption.recorded()
    }

    fn forget_recorded_from(&self, recorded: usize) {
        self.consumption.forget_from(recorded);
    }

    fn hold_scanned(&self) {
        self.consumption.hold();
    }

    async fn consume_scanned(&self) -> Result<(), Self::Error> {
        match self.consumption.held() {
            Some(ordinal) => self.mark(&[ordinal]).await,
            None => Ok(()),
        }
    }

    async fn unconsumed(
        &self,
        max_term_bytes: usize,
        _cancellation: &CancellationToken,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let ordinals = self
            .index
            .ordinals(&self.graph)
            .await
            .map_err(IndexedReadError::Index)?;
        let scan = Box::new(UnconsumedScan::new(self.index, ordinals, &self.marks));
        Ok(IndexedCursor::new(
            EntrySource::Unconsumed(scan),
            EdgeFilter::Outgoing,
            max_term_bytes,
            &self.consumption,
        ))
    }
}
