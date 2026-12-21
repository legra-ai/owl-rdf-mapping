//! The defect this route had: structure no root reaches was dropped
//! without a report.
use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentReader, Limits, MappingError,
    WithoutLeftoverDetection,
};
use rdf_structural_model::Triple;

use crate::graphs;
use crate::routes::Tracked;
use crate::support::{Graph, run};

fn orphans() -> Vec<Triple> {
    let mut orphans = graphs::restriction_fragment("r");
    orphans.extend(graphs::orphan_list_cell("l"));
    orphans.extend(graphs::descriptor_without_main_triple("d", "Unstated"));
    orphans
}

fn document() -> Vec<Triple> {
    graphs::header().into_iter().chain(orphans()).collect()
}

/// A dangling restriction fragment, an orphan list cell and a descriptor
/// without its main triple: every triple of them is refused as left over,
/// and nothing else is.
#[tokio::test(flavor = "multi_thread")]
async fn rootless_triples_are_reported_on_the_rdf_read_route() {
    let read = Tracked::read(document()).await;
    let descriptor = graphs::descriptor_without_main_triple("d", "Unstated");
    for orphan in orphans() {
        // The descriptor's triples have a refusal of their own kind.
        let kind = if descriptor.contains(&orphan) {
            "AnnotatedTripleAbsent"
        } else {
            "Unconsumed"
        };
        assert!(
            read.reported.refuses(kind, &orphan),
            "silently dropped: {orphan:?}"
        );
    }
    assert_eq!(read.leftovers.len(), orphans().len() - descriptor.len());
    assert_eq!(read.reported.refusals.len(), orphans().len());
    assert_eq!(read.stats.leftovers, orphans().len() as u64);
}

/// A document every triple of which is mapped reports no left-over.
#[tokio::test(flavor = "multi_thread")]
async fn a_mapped_document_leaves_nothing_over() {
    let read = Tracked::read(graphs::header()).await;
    assert_eq!(read.reported.refusals, Vec::<String>::new());
    assert_eq!(read.stats.leftovers, 0);
    assert_eq!(read.stats.scanned, graphs::header().len() as u64);
}

/// Without detection the same orphans are dropped, and the read says so
/// in its type: its coverage is `LeftoversUnchecked`, not `Complete`.
#[test]
fn the_named_opt_out_reports_none_and_says_so() {
    let graph = WithoutLeftoverDetection::new(Graph::new(document()));
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    assert!(reader.coverage().is_none(), "no coverage before the end");
    while let Some(entry) = run(reader.next()).unwrap() {
        assert_ne!(entry.outcome().err(), Some(&MappingError::Unconsumed));
    }
    let coverage: owl_rdf_mapping::LeftoversUnchecked = reader.coverage().expect("ended");
    let _ = coverage;
}
