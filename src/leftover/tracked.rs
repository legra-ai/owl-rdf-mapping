//! Any [`RdfRead`] with bounded, spill-backed consumption tracking.
use rdf_structural_model::Term;
use tokio::sync::Mutex;

use super::cursor::Source;
use super::marks::Marks;
use super::recorder::Recorder;
use super::{
    LeftoverBudget, LeftoverSpill, LeftoverStats, TrackedCursor, TrackedReadError, TripleIdentity,
};
use crate::{CancellationToken, Complete, ConsumptionRead, Pattern, RdfRead, Row};

/// A graph read through [`RdfRead`] that also knows which triples a
/// whole-document read consumed, so the read reports every left-over
/// triple, as it does over an index.
///
/// The wrapped graph needs nothing beyond [`RdfRead`]. While the document
/// reader scans, the tracked graph appends every scanned triple to an
/// encrypted log on disk and hands its [`TripleIdentity`] to one sort and
/// the identity of every consumed triple to another. When the scan has
/// ended it merges the two sorted streams once: a scanned triple without a
/// mark is left over.
/// Left-over rows are then read back from the log and served in scan order.
///
/// Memory does not grow with the graph. The sorts are admitted by the
/// `sort_governor::SorterHandle` of the [`LeftoverSpill`], held within its
/// byte ceiling and spilled to its scratch directory past it. Beside them
/// the graph holds the identities one item's decode was served (at most
/// [`crate::Limits::axiom_bytes`] of 32 bytes each), less than 2 MiB for
/// the log, and one window of left-over rows of at most
/// [`LeftoverBudget::window_bytes`].
///
/// The cost is paid per scanned triple: it is encoded and hashed once,
/// written to the log once, and its 32-byte identity is sorted, as is the
/// identity of every consumed mark. The wrapped graph is scanned once, by
/// the reader; it is not scanned again. The log is read back only when rows
/// are left over: once in each pass over them, up to the last one.
///
/// A tracked graph follows one whole-document read. Use a new one for the
/// next read.
pub struct TrackedGraph<R> {
    graph: R,
    recorder: Recorder,
    marks: Mutex<Marks>,
}

impl<R: RdfRead> TrackedGraph<R> {
    /// Track what a read of `graph` consumes. Sorts and the row log go
    /// where `spill` says; `budget` bounds the window of left-over rows.
    #[must_use]
    pub fn new(graph: R, spill: &LeftoverSpill, budget: LeftoverBudget) -> Self {
        Self {
            graph,
            recorder: Recorder::default(),
            marks: Mutex::new(Marks::new(spill, budget)),
        }
    }

    /// The wrapped graph.
    #[must_use]
    pub const fn graph(&self) -> &R {
        &self.graph
    }

    /// The counters of this read so far.
    pub async fn stats(&self) -> LeftoverStats {
        self.marks.lock().await.stats()
    }

    /// End the read and remove its temporary files before returning.
    ///
    /// A graph dropped without this removes them from a task on the Tokio
    /// runtime it is dropped in, which a program that ends right after its
    /// read may not wait for.
    ///
    /// # Errors
    ///
    /// A file or directory could not be removed. The others were, and the
    /// error is about the first one.
    pub async fn close(self) -> Result<(), TrackedReadError<R::Error>> {
        self.marks.into_inner().close().await
    }

    /// Note the row the document scan served, or its end.
    pub(super) async fn scanned(
        &self,
        row: Option<&Row<'_>>,
    ) -> Result<(), TrackedReadError<R::Error>> {
        let mut marks = self.marks.lock().await;
        match row {
            Some(row) => self.recorder.scanned(marks.scanned(row).await?),
            None => marks.end_scan(),
        }
        Ok(())
    }

    /// Note a row a subject-bound query served.
    pub(super) fn served(&self, row: &Row<'_>) -> Result<(), TrackedReadError<R::Error>> {
        if self.recorder.is_recording() {
            self.recorder.served(TripleIdentity::of(row)?);
        }
        Ok(())
    }

    pub(super) async fn next_leftover(
        &self,
        generation: u64,
    ) -> Result<Option<Row<'static>>, TrackedReadError<R::Error>> {
        self.marks.lock().await.next_leftover(generation).await
    }
}

impl<R: RdfRead> RdfRead for TrackedGraph<R> {
    type Error = TrackedReadError<R::Error>;
    type Cursor<'b>
        = TrackedCursor<'b, R>
    where
        Self: 'b;

    async fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let recorded = pattern.subject.is_some();
        let inner = self
            .graph
            .query(pattern, max_term_bytes)
            .await
            .map_err(TrackedReadError::Graph)?;
        let source = if recorded {
            Source::Recorded(inner)
        } else {
            Source::Plain(inner)
        };
        Ok(TrackedCursor::new(self, source))
    }

    async fn annotations_of(
        &self,
        source: &Term,
        target: &Term,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let inner = self
            .graph
            .annotations_of(source, target, max_term_bytes)
            .await
            .map_err(TrackedReadError::Graph)?;
        Ok(TrackedCursor::new(self, Source::Plain(inner)))
    }

    fn scans_ontologies_first(&self) -> bool {
        self.graph.scans_ontologies_first()
    }
}

impl<R: RdfRead> ConsumptionRead for TrackedGraph<R> {
    type Coverage = Complete;

    async fn scan(&self, max_term_bytes: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        self.marks.lock().await.open_scan()?;
        let inner = self
            .graph
            .query(Pattern::default(), max_term_bytes)
            .await
            .map_err(TrackedReadError::Graph)?;
        Ok(TrackedCursor::new(self, Source::Scan(inner)))
    }

    fn begin_consumption(&self) {
        self.recorder.begin();
    }

    async fn end_consumption(&self, consumed: bool) -> Result<(), Self::Error> {
        let recorded = self.recorder.end();
        if consumed {
            self.marks.lock().await.mark(&recorded).await?;
        }
        Ok(())
    }

    fn recorded(&self) -> usize {
        self.recorder.recorded()
    }

    fn forget_recorded_from(&self, recorded: usize) {
        self.recorder.forget_from(recorded);
    }

    fn hold_scanned(&self) {
        self.recorder.hold();
    }

    async fn consume_scanned(&self) -> Result<(), Self::Error> {
        match self.recorder.held() {
            Some(identity) => self.marks.lock().await.mark(&[identity]).await,
            None => Ok(()),
        }
    }

    async fn unconsumed(
        &self,
        _max_term_bytes: usize,
        cancellation: &CancellationToken,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let generation = self.marks.lock().await.open_pass(cancellation).await?;
        Ok(TrackedCursor::new(self, Source::Leftovers(generation)))
    }
}
