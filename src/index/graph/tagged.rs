//! Whole-document reverse mapping of one indexed graph, tagged by graph.
use rdf_structural_model::GraphName;

use super::{IndexedGraph, IndexedReadError};
use crate::index::QuadIndex;
use crate::{
    CancellationToken, Complete, DeclarationLookup, DocumentEntry, DocumentReader, Limits,
    ReadError,
};

/// A document entry with the graph its main triple came from.
///
/// The graph is kept beside the axiom, not inside the structural model.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphEntry<'a> {
    graph: &'a GraphName,
    entry: DocumentEntry<'a>,
}

impl<'a> GraphEntry<'a> {
    /// The source graph.
    #[must_use]
    pub fn graph(&self) -> &'a GraphName {
        self.graph
    }

    /// The decoded entry.
    #[must_use]
    pub fn entry(&self) -> &DocumentEntry<'a> {
        &self.entry
    }

    /// The source graph and the entry.
    #[must_use]
    pub fn into_parts(self) -> (&'a GraphName, DocumentEntry<'a>) {
        (self.graph, self.entry)
    }
}

/// Why reading a document through index `I` under declaration lookup `D`
/// failed: the index's read error, or the lookup's own.
type GraphReadError<I, D> =
    ReadError<IndexedReadError<<I as QuadIndex>::Error>, <D as DeclarationLookup>::Error>;

/// A [`DocumentReader`] over one [`IndexedGraph`] that tags every entry with
/// that graph. Map the union of a dataset by indexing it with
/// [`crate::index::GraphScope::Union`] and reading the default graph.
pub struct GraphDocumentReader<'a, I: QuadIndex, D> {
    reader: DocumentReader<'a, IndexedGraph<'a, I>, D>,
    graph: &'a GraphName,
}

impl<'a, I: QuadIndex, D: DeclarationLookup> GraphDocumentReader<'a, I, D> {
    /// Read `graph`; nothing is read until [`Self::next`].
    pub fn new(
        graph: &'a IndexedGraph<'a, I>,
        declarations: &'a D,
        limits: &'a Limits,
        cancellation: &'a CancellationToken,
    ) -> Self {
        Self {
            graph: graph.graph(),
            reader: DocumentReader::new(graph, declarations, limits, cancellation),
        }
    }

    /// What this read proves once its stream has ended: an index keeps a
    /// mark per entry, so every triple was mapped or reported. `None`
    /// before the end, and after a stream that ended in an error.
    #[must_use]
    pub fn coverage(&self) -> Option<Complete> {
        self.reader.coverage()
    }

    /// The next tagged entry, or `None` after the graph's last triple.
    ///
    /// # Errors
    /// Index failures and cancellation end the stream.
    ///
    /// The future is `Send`, so a reader runs inside `tokio::spawn`.
    #[allow(
        clippy::should_implement_trait,
        reason = "an async pull: `Iterator::next` cannot await"
    )]
    pub fn next(
        &mut self,
    ) -> impl Future<Output = Result<Option<GraphEntry<'a>>, GraphReadError<I, D>>> + Send + '_
    {
        let graph = self.graph;
        let next = self.reader.next();
        async move { Ok(next.await?.map(|entry| GraphEntry { graph, entry })) }
    }
}
