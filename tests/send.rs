//! Compile-time proof that the whole-document readers' futures are `Send`:
//! each test drives a reader inside `tokio::spawn` on a multi-threaded
//! runtime, which does not compile unless every future it awaits is `Send`.
use std::convert::Infallible;
use std::sync::Arc;

use owl_rdf_mapping::index::{
    GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndex, MemoryQuadIndexWriter,
    QuadIndexWriter,
};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use owl_rdf_mapping::{
    CancellationToken, CoveringDeclarations, DocumentDeclarations, DocumentReader, Limits,
    MappingError, Pattern, RdfRead, ReadError, Row, TripleCursor, WithoutLeftoverDetection,
};
use rdf_structural_model::GraphName;

/// A graph without triples, owning its state.
struct EmptyGraph;

struct EmptyCursor;

impl<'a> TripleCursor<'a> for EmptyCursor {
    type Error = Infallible;

    async fn next(&mut self) -> Result<Option<Row<'a>>, Infallible> {
        Ok(None)
    }
}

impl RdfRead for EmptyGraph {
    type Error = Infallible;
    type Cursor<'a> = EmptyCursor;

    async fn query(
        &self,
        _pattern: Pattern<'_>,
        _max_term_bytes: usize,
    ) -> Result<EmptyCursor, Infallible> {
        Ok(EmptyCursor)
    }
}

/// Whether a read refused the graph for its missing ontology header.
fn headerless<E>(read: Result<bool, ReadError<E>>) -> bool {
    matches!(
        read,
        Err(ReadError::Mapping(MappingError::MissingOntologyHeader))
    )
}

async fn index() -> MemoryQuadIndex {
    MemoryQuadIndexWriter::new(GraphScope::PerGraph)
        .seal()
        .await
        .expect("an empty index seals")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_reader_runs_on_a_spawned_task() {
    let task = tokio::spawn(async move {
        let graph = EmptyGraph;
        let (limits, cancellation) = (Limits::default(), CancellationToken::default());
        let graph = WithoutLeftoverDetection::new(graph);
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        headerless(reader.next().await.map(|entry| entry.is_some()))
    });
    assert!(task.await.expect("joined"));
}

/// The shape GraphArch runs: an owned index and a shared declaration table.
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_document_reader_runs_on_a_spawned_task() {
    let (index, table) = (index().await, Arc::new(VocabularyTable::new()));
    let task = tokio::spawn(async move {
        let graph = IndexedGraph::new(&index, GraphName::Default);
        let (limits, cancellation) = (Limits::default(), CancellationToken::default());
        let covering = CoveringDeclarations::new(table.as_ref());
        let mut plain = GraphDocumentReader::new(&graph, table.as_ref(), &limits, &cancellation);
        let plain = headerless(plain.next().await.map(|entry| entry.is_some()));
        let mut covered = GraphDocumentReader::new(&graph, &covering, &limits, &cancellation);
        plain && headerless(covered.next().await.map(|entry| entry.is_some()))
    });
    assert!(task.await.expect("joined"));
}
