//! The cursor of a tracked graph.
use super::{TrackedGraph, TrackedReadError};
use crate::{RdfRead, Row, TripleCursor};

/// Where a tracked cursor's rows come from.
pub(super) enum Source<'a, R: RdfRead + 'a> {
    /// The one document scan: every row is kept for the final merge.
    Scan(R::Cursor<'a>),
    /// A subject-bound query: rows are recorded while an item decodes.
    Recorded(R::Cursor<'a>),
    /// Any other query, served as the graph serves it.
    Plain(R::Cursor<'a>),
    /// One pass over the left-over rows.
    Leftovers(u64),
}

/// Rows of a [`TrackedGraph`]: the wrapped graph's rows, noted as the
/// tracking needs, or the left-over rows read back from their sort.
pub struct TrackedCursor<'a, R: RdfRead + 'a> {
    graph: &'a TrackedGraph<R>,
    source: Source<'a, R>,
}

impl<'a, R: RdfRead + 'a> TrackedCursor<'a, R> {
    pub(super) const fn new(graph: &'a TrackedGraph<R>, source: Source<'a, R>) -> Self {
        Self { graph, source }
    }
}

impl<'a, R: RdfRead + 'a> TripleCursor<'a> for TrackedCursor<'a, R> {
    type Error = TrackedReadError<R::Error>;

    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        match &mut self.source {
            Source::Scan(inner) => {
                let row = inner.next().await.map_err(TrackedReadError::Graph)?;
                self.graph.scanned(row.as_ref()).await?;
                Ok(row)
            }
            Source::Recorded(inner) => {
                let row = inner.next().await.map_err(TrackedReadError::Graph)?;
                if let Some(row) = &row {
                    self.graph.served(row)?;
                }
                Ok(row)
            }
            Source::Plain(inner) => inner.next().await.map_err(TrackedReadError::Graph),
            Source::Leftovers(generation) => self.graph.next_leftover(*generation).await,
        }
    }
}
