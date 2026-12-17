//! Graph-scoped pattern queries answered by index seeks.
use crate::encode::name;
use rdf_structural_model::{GraphName, Subject, Term};

use super::cursor::{EdgeFilter, EntrySource};
use super::scan::HeaderFirstScan;
use super::{IndexedCursor, IndexedReadError};
use crate::encode::OWL;
use crate::index::QuadIndex;
use crate::{Pattern, RdfRead};

/// One graph of an index, readable by the reverse mapping.
///
/// A subject-bound pattern seeks the subject's group; `(?,
/// owl:annotatedSource, x)` seeks the backlinks stored under `x`; the empty
/// pattern scans the graph with each ontology header group first, then in
/// index order (named typing, then one subject group after another). Any other pattern is refused with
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
                ));
            }
            (Some(subject), predicate, object) => (
                self.index
                    .outgoing(&self.graph, subject, predicate, object)
                    .await,
                EdgeFilter::Outgoing,
            ),
            (None, Some(predicate), Some(object)) if predicate == name(OWL, "annotatedSource") => {
                let source = match object {
                    Term::Iri(value) => Subject::Iri(value.clone()),
                    Term::BlankNode(value) => Subject::BlankNode(value.clone()),
                    _ => return Err(IndexedReadError::UnindexedPattern),
                };
                (
                    self.index.backlinks(&self.graph, &source).await,
                    EdgeFilter::Backlinks,
                )
            }
            _ => return Err(IndexedReadError::UnindexedPattern),
        };
        let entries = EntrySource::Stream(entries.map_err(IndexedReadError::Index)?);
        Ok(IndexedCursor::new(entries, filter, max_term_bytes))
    }

    /// [`HeaderFirstScan`] streams the ontology groups first.
    fn scans_ontologies_first(&self) -> bool {
        true
    }
}
