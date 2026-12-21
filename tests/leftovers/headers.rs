//! Documents with more than one ontology header.
//!
//! Mapping §3.1.2: "the ontology header is extracted from G by matching
//! patterns from Table 4 to G. It MUST be possible to match exactly one
//! such pattern to G in exactly one way." A graph with two header nodes is
//! therefore not an ontology document. Which header a store serves first
//! is the store's choice, so the reader prefers neither: it reads every
//! header alike and then refuses the document as a whole, naming the two
//! least header nodes.
use owl_rdf_mapping::{MappingError, OntologyNode};
use rdf_structural_model::{Subject, Term, Triple};

use crate::graphs;
use crate::routes::{Reported, Tracked, indexed};
use crate::support::{OWL, RDF, iri, triple, vocab};

fn node(local: &str) -> Box<OntologyNode> {
    Box::new(OntologyNode::new(Subject::Iri(iri(&format!(
        "http://example.org/{local}"
    )))))
}

fn assert_both_headers_read(route: &str, reported: &Reported) {
    assert_eq!(
        reported.terminal,
        Some(MappingError::MultipleOntologyHeaders {
            first: node("first"),
            second: node("second"),
        }),
        "{route}"
    );
    assert_eq!(reported.refusals, Vec::<String>::new(), "{route}");
    let count = |needle: &str| {
        reported
            .items
            .iter()
            .filter(|item| item.starts_with(needle))
            .count()
    };
    assert_eq!(count("Ontology("), 2, "{route}: {:#?}", reported.items);
    assert_eq!(count("Header(Import("), 2, "{route}: {:#?}", reported.items);
    assert_eq!(count("Axiom("), 1, "{route}: {:#?}", reported.items);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_headers_refuse_the_document_whatever_the_scan_order() {
    let document = graphs::two_headers();
    let reversed: Vec<Triple> = document.iter().rev().cloned().collect();
    let forward = Tracked::read(document.clone()).await.reported;
    assert_both_headers_read("tracked", &forward);
    let backward = Tracked::read(reversed.clone()).await.reported;
    backward.assert_same(&forward, "reversed scan");
    let index = indexed(document).await;
    assert_both_headers_read("index", &index);
    forward.assert_same(&index, "index");
    indexed(reversed)
        .await
        .assert_same(&index, "index, reversed input");
}

/// With three headers the two least are named, whichever came first.
#[tokio::test(flavor = "multi_thread")]
async fn the_two_least_of_three_headers_are_named() {
    let ontology = Term::Iri(vocab(OWL, "Ontology"));
    let header = |local: &str| {
        triple(
            Subject::Iri(iri(&format!("http://example.org/{local}"))),
            RDF,
            "type",
            ontology.clone(),
        )
    };
    let blank = triple(graphs::blank("anonymous"), RDF, "type", ontology.clone());
    for order in [["third", "first", "second"], ["second", "third", "first"]] {
        let mut document: Vec<Triple> = vec![blank.clone()];
        document.extend(order.iter().map(|local| header(local)));
        for (route, reported) in [
            ("index", indexed(document.clone()).await),
            ("tracked", Tracked::read(document).await.reported),
        ] {
            assert_eq!(
                reported.terminal,
                Some(MappingError::MultipleOntologyHeaders {
                    first: node("first"),
                    second: node("second"),
                }),
                "{route}, {order:?}"
            );
        }
    }
}

/// An ontology another ontology names through an ontology property is not
/// a header (Table 4), so the document has one header and is not refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_referenced_ontology_is_not_a_second_header() {
    let mut document = graphs::two_headers();
    document.push(triple(
        Subject::Iri(iri("http://example.org/first")),
        OWL,
        "priorVersion",
        Term::Iri(iri("http://example.org/second")),
    ));
    document.push(triple(
        Subject::Iri(vocab(OWL, "priorVersion")),
        RDF,
        "type",
        Term::Iri(vocab(OWL, "OntologyProperty")),
    ));
    for (route, reported) in [
        ("index", indexed(document.clone()).await),
        ("tracked", Tracked::read(document).await.reported),
    ] {
        assert_eq!(reported.terminal, None, "{route}: {:#?}", reported.refusals);
    }
}
