//! Any [`RdfRead`] with bounded, spill-backed consumption tracking.
use sort_governor::SorterHandle;
use tokio::sync::Mutex;

use super::cursor::Source;
use super::marks::Marks;
use super::recorder::Recorder;
use super::{LeftoverBudget, LeftoverStats, TrackedCursor, TrackedReadError, TripleIdentity};
use crate::{CancellationToken, Complete, ConsumptionRead, Pattern, RdfRead, Row};

/// A graph read through [`RdfRead`] that also knows which triples a
/// whole-document read consumed, so the read reports every left-over
/// triple, as it does over an index.
///
/// The wrapped graph needs nothing beyond [`RdfRead`]. While the document
/// reader scans, the tracked graph hands every scanned triple and every
/// consumed mark to a sort keyed by [`TripleIdentity`]. When the scan has
/// ended it merges the two sorted streams once: a scanned triple without a
/// mark is left over. Left-over rows are then served in scan order.
///
/// Memory does not grow with the graph. The sorts are admitted by the
/// given `sort_governor::SorterHandle`, held within its byte ceiling and
/// spilled to its scratch directory past it. Beside them the graph holds
/// the identities one item's decode was served (at most
/// [`crate::Limits::max_triples`] of 32 bytes) and one window of left-over
/// rows of at most [`LeftoverBudget::window_bytes`], plus the one row read
/// past it.
///
/// The cost is one sort of the document's triples and one of its marks:
/// each scanned triple is hashed, copied once and written to the sort. The
/// wrapped graph is scanned once, by the reader; it is not scanned again.
///
/// A tracked graph follows one whole-document read. Use a new one for the
/// next read.
pub struct TrackedGraph<R> {
    graph: R,
    recorder: Recorder,
    marks: Mutex<Marks>,
}

impl<R: RdfRead> TrackedGraph<R> {
    /// Track what a read of `graph` consumes. Sorts go through `sorter`;
    /// `budget` bounds the window of left-over rows.
    #[must_use]
    pub fn new(graph: R, sorter: SorterHandle, budget: LeftoverBudget) -> Self {
        Self {
            graph,
            recorder: Recorder::default(),
            marks: Mutex::new(Marks::new(sorter, budget)),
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
