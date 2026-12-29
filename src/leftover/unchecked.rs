//! The explicit way to read a document without left-over detection.
use rdf_structural_model::Term;

use crate::{
    CancellationToken, ConsumptionRead, LeftoversUnchecked, Pattern, RdfRead, Row, TripleCursor,
};

/// A graph read through [`RdfRead`] with left-over detection switched off.
///
/// The document reader still reports every main triple it cannot map. It
/// does not look for triples that belong to no item: a dangling class
/// expression, an orphan list cell or a reification descriptor without its
/// main triple is dropped without a report. Such a read costs nothing
/// beyond the mapping itself, and it never proves that a document mapped
/// completely: its coverage is [`LeftoversUnchecked`], not
/// [`crate::Complete`]. Use [`crate::TrackedGraph`] or an index when the
/// answer matters.
#[derive(Debug)]
pub struct WithoutLeftoverDetection<R>(R);

impl<R: RdfRead> WithoutLeftoverDetection<R> {
    /// Read `graph` and give up the report of left-over triples.
    #[must_use]
    pub const fn new(graph: R) -> Self {
        Self(graph)
    }

    /// The wrapped graph.
    #[must_use]
    pub const fn graph(&self) -> &R {
        &self.0
    }

    /// The wrapped graph, given back.
    #[must_use]
    pub fn into_inner(self) -> R {
        self.0
    }
}

/// A cursor of the wrapped graph, or the empty one that stands for the
/// left-over triples nobody looked for.
pub struct UncheckedCursor<C>(Option<C>);

impl<'a, C: TripleCursor<'a>> TripleCursor<'a> for UncheckedCursor<C> {
    type Error = C::Error;

    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        match &mut self.0 {
            Some(cursor) => cursor.next().await,
            None => Ok(None),
        }
    }
}

impl<R: RdfRead> RdfRead for WithoutLeftoverDetection<R> {
    type Error = R::Error;
    type Cursor<'b>
        = UncheckedCursor<R::Cursor<'b>>
    where
        Self: 'b;

    async fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(UncheckedCursor(Some(
            self.0.query(pattern, max_term_bytes).await?,
        )))
    }

    async fn annotations_of(
        &self,
        source: &Term,
        target: &Term,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let found = self.0.annotations_of(source, target, max_term_bytes);
        Ok(UncheckedCursor(Some(found.await?)))
    }

    fn scans_ontologies_first(&self) -> bool {
        self.0.scans_ontologies_first()
    }
}

impl<R: RdfRead> ConsumptionRead for WithoutLeftoverDetection<R> {
    type Coverage = LeftoversUnchecked;

    async fn scan(&self, max_term_bytes: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        self.query(Pattern::default(), max_term_bytes).await
    }

    fn begin_consumption(&self) {}

    async fn end_consumption(&self, _consumed: bool) -> Result<(), Self::Error> {
        Ok(())
    }

    fn recorded(&self) -> usize {
        0
    }

    fn forget_recorded_from(&self, _recorded: usize) {}

    fn hold_scanned(&self) {}

    async fn consume_scanned(&self) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn unconsumed(
        &self,
        _max_term_bytes: usize,
        _cancellation: &CancellationToken,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(UncheckedCursor(None))
    }
}
