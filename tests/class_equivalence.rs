//! Forward mapping of class equivalence (Mapping Table 1): the
//! `owl:equivalentClass` triple, and its pairwise chain over more than two
//! class expressions, each read back to the same structural axiom.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, OwlLiteral,
};
use rdf_structural_model::{Term, Triple};
use support::*;

fn class(name: &str) -> ClassExpression {
    ClassExpression::named(iri(name))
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
fn binary_class_equivalence_round_trips_with_reified_annotations() {
    let axiom = Axiom::equivalent_classes(vec![
        class("urn:A"),
        ClassExpression::object_intersection_of(vec![
            class("urn:B"),
            ClassExpression::object_complement_of(class("urn:C")),
        ])
        .unwrap(),
    ])
    .unwrap();
    for expected in [axiom.clone(), axiom.with_annotations(note())] {
        let output = map(&expected);
        assert_eq!(output.root.predicate(), &vocab(OWL, "equivalentClass"));
        let annotated = !expected.annotations().is_empty();
        assert_eq!(reified(&output.triples), usize::from(annotated));
        assert_eq!(decode(&output.root, output.triples).unwrap(), expected);
    }
}

/// Table 1 writes `EquivalentClasses(CE1 … CEn)` for n > 2 as the pairwise
/// chain `T(CE1) owl:equivalentClass T(CE2) . …`, reifying every main triple
/// and translating an interior anonymous operand once per triple, since its
/// blank node may be the object of one triple only. Each triple reads back as
/// one binary axiom.
#[test]
fn nary_class_equivalence_maps_to_the_pairwise_chain() {
    let expected = Axiom::equivalent_classes(vec![
        class("urn:A"),
        ClassExpression::object_complement_of(class("urn:B")),
        class("urn:C"),
    ])
    .unwrap()
    .with_annotations(note());
    let Axiom::EquivalentClasses { classes, .. } = &expected else {
        unreachable!("constructed as EquivalentClasses")
    };
    let output = map(&expected);
    let chain: Vec<&Triple> = output
        .triples
        .iter()
        .filter(|row| row.predicate() == &vocab(OWL, "equivalentClass"))
        .collect();
    assert_eq!(chain.len(), 2);
    assert_eq!(reified(&output.triples), 2);
    assert_eq!(&output.root, chain[1]);
    let complements = output
        .triples
        .iter()
        .filter(|row| row.predicate() == &vocab(OWL, "complementOf"))
        .count();
    assert_eq!(complements, 2);
    for (row, pair) in chain.into_iter().zip(classes.as_slice().windows(2)) {
        let binary = Axiom::equivalent_classes(pair.to_vec())
            .unwrap()
            .with_annotations(note());
        assert_eq!(decode(row, output.triples.clone()).unwrap(), binary);
    }
}
