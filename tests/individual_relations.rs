//! Forward mapping of individual equality and inequality (Mapping Table 1):
//! `owl:sameAs`, `owl:differentFrom` and the `owl:AllDifferent` descriptor,
//! each read back to the same structural axiom.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, Individual, OwlLiteral,
};
use rdf_structural_model::{BlankNodeId, Term, Triple};
use support::*;

fn named(local: &str) -> Individual {
    Individual::named(iri(&format!("http://example.org/{local}")))
}

fn anonymous(label: &str) -> Individual {
    Individual::anonymous(BlankNodeId::try_new(iri("urn:individuals"), label.to_owned()).unwrap())
}

fn note() -> AxiomAnnotations {
    AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:note"),
        AnnotationValue::Literal(OwlLiteral::string("evidence")),
    )])
}

fn map(axiom: &Axiom) -> MappedAxiom {
    map_axiom(
        axiom,
        iri("urn:generated"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap()
}

fn decode(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}

fn reified(triples: &[Triple]) -> usize {
    triples
        .iter()
        .filter(|row| row.object() == &Term::Iri(vocab(OWL, "Axiom")))
        .count()
}

#[test]
fn binary_individual_relations_round_trip_with_reified_annotations() {
    for (axiom, predicate) in [
        (
            Axiom::same_individual(vec![named("a"), anonymous("b")]).unwrap(),
            "sameAs",
        ),
        (
            Axiom::different_individuals(vec![anonymous("a"), named("b")]).unwrap(),
            "differentFrom",
        ),
    ] {
        for expected in [axiom.clone(), axiom.with_annotations(note())] {
            let output = map(&expected);
            assert_eq!(output.root.predicate(), &vocab(OWL, predicate));
            let annotated = !expected.annotations().is_empty();
            assert_eq!(reified(&output.triples), usize::from(annotated));
            assert_eq!(decode(&output.root, output.triples).unwrap(), expected);
        }
    }
}

#[test]
fn nary_different_individuals_map_to_an_annotated_all_different_descriptor() {
    let expected = Axiom::different_individuals(vec![named("a"), anonymous("b"), named("c")])
        .unwrap()
        .with_annotations(note());
    let output = map(&expected);
    assert_eq!(output.root.predicate(), &vocab(RDF, "type"));
    assert_eq!(output.root.object(), &Term::Iri(vocab(OWL, "AllDifferent")));
    assert!(output.triples.contains(&triple(
        output.root.subject().clone(),
        "urn:",
        "note",
        Term::Literal(OwlLiteral::string("evidence")),
    )));
    assert!(
        output
            .triples
            .iter()
            .any(|row| row.predicate() == &vocab(OWL, "members"))
    );
    assert_eq!(reified(&output.triples), 0);
    assert_eq!(decode(&output.root, output.triples).unwrap(), expected);
}

/// Table 1 writes `SameIndividual(a1 … an)` for n > 2 as the pairwise chain
/// `a1 owl:sameAs a2 . … an-1 owl:sameAs an`, reifying every main triple. Each
/// triple reads back as one binary axiom: the n-ary axiom is not recoverable.
#[test]
fn nary_same_individual_maps_to_the_pairwise_chain() {
    let expected = Axiom::same_individual(vec![named("a"), anonymous("b"), named("c")])
        .unwrap()
        .with_annotations(note());
    let Axiom::SameIndividual { individuals, .. } = &expected else {
        unreachable!("constructed as SameIndividual")
    };
    let output = map(&expected);
    let chain: Vec<&Triple> = output
        .triples
        .iter()
        .filter(|row| row.predicate() == &vocab(OWL, "sameAs"))
        .collect();
    assert_eq!(chain.len(), 2);
    assert_eq!(reified(&output.triples), 2);
    assert_eq!(&output.root, chain[1]);
    for (row, pair) in chain.into_iter().zip(individuals.as_slice().windows(2)) {
        let binary = Axiom::same_individual(pair.to_vec())
            .unwrap()
            .with_annotations(note());
        assert_eq!(decode(row, output.triples.clone()).unwrap(), binary);
    }
}
