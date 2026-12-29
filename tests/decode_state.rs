//! Reverse decoding retains only the edge set a structural judgement needs.
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, read_axiom};
use owl_structural_model::{Axiom, ClassExpression};
use rdf_structural_model::{Subject, Term, Triple};
use support::*;

/// A named class with many unrelated `rdf:type` statements. Typing is probed
/// with exact patterns, so none of these rows is retained or charged.
fn crowded_graph(extra: usize) -> (Triple, Graph<'static>) {
    let root = triple(
        Subject::Iri(iri("urn:A")),
        RDFS,
        "subClassOf",
        Term::Iri(iri("urn:B")),
    );
    // bounded: the fixture holds a fixed number of rows chosen by the test.
    let mut rows = vec![root.clone()];
    for index in 0..extra {
        rows.push(Triple::new(
            Subject::Iri(iri("urn:A")),
            vocab(RDF, "type"),
            Term::Iri(iri(&format!("urn:meta:{index}"))),
        ));
    }
    (root, Graph::new(rows))
}

#[test]
fn unrelated_types_are_probed_not_collected() {
    let (root, graph) = crowded_graph(1000);
    let limits = Limits {
        // Room for a few rows, not for one with each type.
        axiom_bytes: (32 << 10).try_into().unwrap(),
        ..Limits::default()
    };
    let axiom = run(read_axiom(
        &root,
        &graph,
        &owl_rdf_mapping::DocumentDeclarations,
        &limits,
        &CancellationToken::default(),
    ))
    .unwrap();
    assert_eq!(
        axiom,
        Axiom::sub_class_of(
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B")),
        )
    );
}
