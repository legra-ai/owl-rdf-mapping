//! Graph-scoped pattern queries answered by index seeks.
use rdf_structural_model::{GraphName, Subject, Term};

use super::cursor::EdgeFilter;
use super::{IndexedCursor, IndexedReadError};
use crate::encode::{OWL, iri};
use crate::index::QuadIndex;
use crate::{Pattern, RdfRead};

/// One graph of an index, readable by the reverse mapping.
///
/// A subject-bound pattern seeks the subject's group; `(?,
/// owl:annotatedSource, x)` seeks the backlinks stored under `x`; the empty
/// pattern scans the graph in index order (named typing first, then one
/// subject group after another). Any other pattern is refused with
/// [`IndexedReadError::UnindexedPattern`] rather than answered by a scan.
#[derive(Debug)]
pub struct IndexedGraph<'a, I> {
    index: &'a I,
    graph: GraphName,
}

impl<'a, I: QuadIndex> IndexedGraph<'a, I> {
    /// Read `graph` of `index`.
    #[must_use]
    pub fn new(index: &'a I, graph: GraphName) -> Self {
        Self { index, graph }
    }

    /// The graph read.
    #[must_use]
    pub fn graph(&self) -> &GraphName {
        &self.graph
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
        pattern: Pattern,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        let (entries, filter) = match (&pattern.subject, &pattern.predicate, &pattern.object) {
            (Some(subject), _, _) => (
                self.index.group(&self.graph, subject).await,
                EdgeFilter::Outgoing,
            ),
            (None, Some(predicate), Some(object)) if predicate == &iri(OWL, "annotatedSource") => {
                let source = match object {
                    Term::Iri(value) => Subject::Iri(value.clone()),
                    Term::BlankNode(value) => Subject::BlankNode(value.clone()),
                    _ => return Err(IndexedReadError::UnindexedPattern),
                };
                (
                    self.index.group(&self.graph, &source).await,
                    EdgeFilter::Backlinks,
                )
            }
            (None, None, None) => (self.index.roots(&self.graph).await, EdgeFilter::Outgoing),
            _ => return Err(IndexedReadError::UnindexedPattern),
        };
        let entries = entries.map_err(IndexedReadError::Index)?;
        Ok(IndexedCursor::new(entries, pattern, filter, max_term_bytes))
    }
}
