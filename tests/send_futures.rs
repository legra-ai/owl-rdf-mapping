//! Every mapper future is `Send`: a generic consumer can move a document
//! reader onto a multi-threaded runtime.
mod support;

use owl_rdf_mapping::{
    CancellationToken, DeclarationLookup, DocumentDeclarations, DocumentReader, Limits, RdfRead,
    WithoutLeftoverDetection,
};
use support::*;

/// Read a whole document on a spawned task; compiles only if the reader's
/// futures are `Send` for any `Send` graph and declaration lookup.
async fn count_entries<R, D>(graph: R, declarations: D) -> usize
where
    R: RdfRead + Send + 'static,
    D: DeclarationLookup<R::Error> + Send + 'static,
{
    tokio::spawn(async move {
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let graph = WithoutLeftoverDetection::new(graph);
        let mut reader = DocumentReader::new(&graph, &declarations, &limits, &cancellation);
        let mut entries = 0;
        while let Ok(Some(_)) = reader.next().await {
            entries += 1;
        }
        entries
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_generic_consumer_can_spawn_the_document_reader() {
    let graph = Graph::new(vec![
        declaration("urn:A", "Class"),
        declaration("urn:p", "ObjectProperty"),
    ]);
    assert_eq!(count_entries(graph, DocumentDeclarations).await, 2);
}
