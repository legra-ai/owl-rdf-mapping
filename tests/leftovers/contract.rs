//! The contract of a tracked graph: one scan, read to its end, on any task.
use owl_rdf_mapping::leftover::{LeftoverBudget, TrackedReadError};
use std::convert::Infallible;

use owl_rdf_mapping::{
    CancellationToken, Complete, ConsumptionRead, DocumentDeclarations, DocumentReader, Limits,
    MappingError, OwnedPattern, Pattern, RdfRead, ReadError, Row, TrackedGraph, TripleCursor,
};
use rdf_structural_model::Triple;

use crate::graphs;
use crate::routes::spill;
use crate::support::Graph;

fn tracked(scratch: &tempfile::TempDir) -> TrackedGraph<Graph<'static>> {
    let mut triples = graphs::header();
    triples.extend(graphs::restriction_fragment("r"));
    TrackedGraph::new(
        Graph::new(triples),
        &spill(scratch.path(), 64 << 20),
        LeftoverBudget::DEFAULT,
    )
}

/// What was never scanned cannot be judged: asking before the scan ended
/// is refused.
#[tokio::test(flavor = "multi_thread")]
async fn leftovers_before_the_end_of_the_scan_are_refused() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(&scratch);
    let cancellation = CancellationToken::default();
    let unopened = graph.unconsumed(65536, &cancellation).await;
    assert!(matches!(unopened, Err(TrackedReadError::ScanIncomplete)));
    let mut scan = graph.scan(65536).await.expect("scan");
    assert!(scan.next().await.expect("row").is_some());
    let midway = graph.unconsumed(65536, &cancellation).await;
    assert!(matches!(midway, Err(TrackedReadError::ScanIncomplete)));
}

/// A tracked graph follows one read: a second scan is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_scan_is_refused() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(&scratch);
    let first = graph.scan(65536).await;
    assert!(first.is_ok());
    assert!(matches!(
        graph.scan(65536).await,
        Err(TrackedReadError::ScanRepeated)
    ));
}

/// A pass over the left-over rows is read to its end before the next.
#[tokio::test(flavor = "multi_thread")]
async fn an_unfinished_pass_is_refused() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(&scratch);
    let cancellation = CancellationToken::default();
    let mut scan = graph.scan(65536).await.expect("scan");
    while scan.next().await.expect("row").is_some() {}
    let mut first = graph.unconsumed(65536, &cancellation).await.expect("pass");
    assert!(first.next().await.expect("row").is_some());
    assert!(matches!(
        graph.unconsumed(65536, &cancellation).await,
        Err(TrackedReadError::PassIncomplete)
    ));
}

/// Cancelling during the final merge ends the read as a cancellation.
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_the_final_merge_is_a_cancellation() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(&scratch);
    let cancellation = CancellationToken::default();
    let mut scan = graph.scan(65536).await.expect("scan");
    while scan.next().await.expect("row").is_some() {}
    cancellation.cancel();
    assert!(matches!(
        graph.unconsumed(65536, &cancellation).await,
        Err(TrackedReadError::Cancelled)
    ));
}

/// A graph without a header ends in the typed header refusal after its
/// left-over triples, as on the index route, and proves no coverage.
#[tokio::test(flavor = "multi_thread")]
async fn a_headerless_graph_reports_leftovers_then_the_missing_header() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = TrackedGraph::new(
        Graph::new(graphs::restriction_fragment("r")),
        &spill(scratch.path(), 64 << 20),
        LeftoverBudget::DEFAULT,
    );
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut leftovers = 0;
    let end = loop {
        match reader.next().await {
            Ok(Some(entry)) => {
                assert_eq!(entry.outcome().err(), Some(&MappingError::Unconsumed));
                leftovers += 1;
            }
            other => break other.map(|entry| entry.is_some()),
        }
    };
    assert_eq!(leftovers, 2);
    assert!(matches!(
        end,
        Err(ReadError::Mapping(MappingError::MissingOntologyHeader))
    ));
    assert!(reader.coverage().is_none());
}

/// A graph owning its rows, as a store handle does.
struct Rows(Vec<Triple>);

struct RowCursor<'a> {
    rows: std::slice::Iter<'a, Triple>,
    pattern: OwnedPattern,
}

impl<'a> TripleCursor<'a> for RowCursor<'a> {
    type Error = Infallible;

    async fn next(&mut self) -> Result<Option<Row<'a>>, Infallible> {
        let pattern = &self.pattern;
        Ok(self.rows.find(|row| pattern.matches(row)).map(Row::of))
    }
}

impl RdfRead for Rows {
    type Error = Infallible;
    type Cursor<'a> = RowCursor<'a>;

    async fn query(&self, pattern: Pattern<'_>, _max: usize) -> Result<RowCursor<'_>, Infallible> {
        Ok(RowCursor {
            rows: self.0.iter(),
            pattern: pattern.owned(),
        })
    }
}

/// The tracked reader's futures are `Send`: it runs on a spawned task, and
/// its coverage is `Complete`.
#[tokio::test(flavor = "multi_thread")]
async fn a_tracked_reader_runs_on_a_spawned_task() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let mut triples = graphs::header();
    triples.extend(graphs::restriction_fragment("r"));
    let graph = TrackedGraph::new(
        Rows(triples),
        &spill(scratch.path(), 64 << 20),
        LeftoverBudget::DEFAULT,
    );
    let task = tokio::spawn(async move {
        let (limits, cancellation) = (Limits::default(), CancellationToken::default());
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        let mut refused = 0;
        while let Some(entry) = reader.next().await.expect("read") {
            refused += usize::from(entry.outcome().is_err());
        }
        let coverage: Option<Complete> = reader.coverage();
        (refused, coverage.is_some())
    });
    assert_eq!(task.await.expect("joined"), (2, true));
}

/// A declaration lookup fails with its own error type. Over a tracked
/// graph it arrives in `ReadError::Declarations`, beside the graph's
/// `TrackedReadError`, with no wrapping in `TrackedReadError::Graph`.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_lookup_keeps_its_own_error_type_over_a_tracked_graph() {
    let mut triples = graphs::header();
    triples.push(crate::support::triple(
        rdf_structural_model::Subject::Iri(crate::support::iri("urn:x")),
        crate::support::RDF,
        "type",
        rdf_structural_model::Term::Iri(crate::support::iri("urn:Imported")),
    ));
    let failure = crate::routes::unreachable_lookup(triples).await;
    assert!(matches!(
        failure,
        Some(ReadError::Declarations(crate::routes::ClosureUnreachable))
    ));
}
