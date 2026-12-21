//! Both routes report the same refusals, and the same items, for the same
//! graph.
use std::num::NonZeroUsize;

use owl_rdf_mapping::leftover::LeftoverBudget;
use rdf_structural_model::Term;

use crate::document::Fixture;
use crate::graphs;
use crate::routes::{Tracked, indexed};
use crate::support::{OWL, vocab};

/// A window that holds two or three rows of these fixtures, so the final
/// passes cross many window boundaries.
fn narrow() -> LeftoverBudget {
    LeftoverBudget::new(NonZeroUsize::new(1024).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn hand_made_graphs_report_the_same_on_both_routes() {
    let mut with_leftovers = 0;
    for (name, triples) in graphs::cases() {
        if name == "no header" {
            continue;
        }
        let index = indexed(triples.clone()).await;
        let tracked = Tracked::read(triples.clone()).await;
        tracked.reported.assert_same(&index, name);
        let narrow = Tracked::read_within(triples, 64 << 20, narrow())
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        narrow
            .reported
            .assert_same(&index, &format!("{name}, narrow window"));
        with_leftovers += usize::from(index.leftover_count() > 0);
    }
    assert!(
        with_leftovers >= 8,
        "only {with_leftovers} cases left anything over"
    );
}

/// Every W3C fixture, and every fixture with each of its triples removed
/// in turn: removing a triple leaves the rest of its construct dangling.
#[tokio::test(flavor = "multi_thread")]
async fn w3c_documents_report_the_same_on_both_routes() {
    let (mut documents, mut with_leftovers) = (0, 0);
    for file in Fixture::all() {
        let triples = Fixture::new(file).triples();
        let index = indexed(triples.clone()).await;
        let tracked = Tracked::read(triples.clone()).await;
        tracked.reported.assert_same(&index, file);
        documents += 1;
        for removed in 0..triples.len() {
            let mut cut = triples.clone();
            let gone = cut.remove(removed);
            let ontology = Term::Iri(vocab(OWL, "Ontology"));
            if cut.iter().all(|triple| triple.object() != &ontology) {
                // Without its header the document ends in an error on
                // both routes; `no_header` covers it.
                let _ = gone;
                continue;
            }
            let index = indexed(cut.clone()).await;
            if index.has_second_header() {
                // Which of two headers is the document's and which is
                // refused follows the order a store scans in.
                continue;
            }
            let tracked = Tracked::read_within(cut, 64 << 20, narrow())
                .await
                .unwrap_or_else(|error| panic!("{file} without {gone:?}: {error:?}"));
            tracked
                .reported
                .assert_same(&index, &format!("{file} without {gone:?}"));
            documents += 1;
            with_leftovers += usize::from(index.leftover_count() > 0);
        }
    }
    assert!(documents > 300, "only {documents} documents compared");
    assert!(
        with_leftovers > 30,
        "only {with_leftovers} left anything over"
    );
}
