//! Forward mapping of property relations (Mapping Table 1):
//! `owl:inverseOf`, `owl:equivalentProperty`, `owl:propertyDisjointWith` and
//! the `owl:AllDisjointProperties` descriptor, each read back to the same
//! structural axiom from a graph that declares its properties.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ObjectPropertyExpression, OwlLiteral,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::*;

fn ex(local: &str) -> iri_rfc3987::Iri<String> {
    iri(&format!("http://example.org/{local}"))
}

fn op(local: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(ex(local))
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

/// Declarations of the object properties `p*` and data properties `d*`.
fn declarations() -> Vec<Triple> {
    let mut rows = Vec::new();
    for (local, kind) in [
        ("p", "ObjectProperty"),
        ("q", "ObjectProperty"),
        ("r", "ObjectProperty"),
        ("d", "DatatypeProperty"),
        ("e", "DatatypeProperty"),
        ("f", "DatatypeProperty"),
    ] {
        rows.push(triple(
            Subject::Iri(ex(local)),
            RDF,
            "type",
            Term::Iri(vocab(OWL, kind)),
        ));
    }
    rows
}

fn decode(
    root: &Triple,
    mut rows: Vec<Triple>,
) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    rows.extend(declarations());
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
fn binary_property_relations_round_trip_with_reified_annotations() {
    let inverse = ObjectPropertyExpression::inverse_of(ex("q"));
    for (axiom, predicate) in [
        (
            Axiom::inverse_object_properties(op("p"), inverse.clone()),
            "inverseOf",
        ),
        (
            Axiom::equivalent_object_properties(vec![op("p"), inverse.clone()]).unwrap(),
            "equivalentProperty",
        ),
        (
            Axiom::equivalent_data_properties(vec![ex("d"), ex("e")]).unwrap(),
            "equivalentProperty",
        ),
        (
            Axiom::disjoint_object_properties(vec![op("p"), inverse]).unwrap(),
            "propertyDisjointWith",
        ),
        (
            Axiom::disjoint_data_properties(vec![ex("d"), ex("e")]).unwrap(),
            "propertyDisjointWith",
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
fn nary_disjoint_properties_map_to_an_annotated_all_disjoint_properties_descriptor() {
    for axiom in [
        Axiom::disjoint_object_properties(vec![
            op("p"),
            ObjectPropertyExpression::inverse_of(ex("q")),
            op("r"),
        ])
        .unwrap(),
        Axiom::disjoint_data_properties(vec![ex("d"), ex("e"), ex("f")]).unwrap(),
    ] {
        let expected = axiom.with_annotations(note());
        let output = map(&expected);
        assert_eq!(output.root.predicate(), &vocab(RDF, "type"));
        assert_eq!(
            output.root.object(),
            &Term::Iri(vocab(OWL, "AllDisjointProperties"))
        );
        assert!(output.triples.contains(&triple(
            output.root.subject().clone(),
            "urn:",
            "note",
            Term::Literal(OwlLiteral::string("evidence")),
        )));
        assert_eq!(reified(&output.triples), 0);
        assert_eq!(decode(&output.root, output.triples).unwrap(), expected);
    }
}

/// Table 1 writes n > 2 equivalent properties as the pairwise chain
/// `p1 owl:equivalentProperty p2 . … pn-1 owl:equivalentProperty pn`, each
/// main triple reified. Each reads back as one binary axiom.
#[test]
fn nary_equivalent_properties_map_to_the_pairwise_chain() {
    let object = Axiom::equivalent_object_properties(vec![op("p"), op("q"), op("r")]).unwrap();
    let data = Axiom::equivalent_data_properties(vec![ex("d"), ex("e"), ex("f")]).unwrap();
    for axiom in [object, data] {
        let expected = axiom.with_annotations(note());
        let pairs: Vec<Axiom> = match &expected {
            Axiom::EquivalentObjectProperties { properties, .. } => properties
                .as_slice()
                .windows(2)
                .map(|pair| Axiom::equivalent_object_properties(pair.to_vec()).unwrap())
                .collect(),
            Axiom::EquivalentDataProperties { properties, .. } => properties
                .as_slice()
                .windows(2)
                .map(|pair| Axiom::equivalent_data_properties(pair.to_vec()).unwrap())
                .collect(),
            _ => unreachable!("constructed as an equivalence"),
        };
        let output = map(&expected);
        let chain: Vec<&Triple> = output
            .triples
            .iter()
            .filter(|row| row.predicate() == &vocab(OWL, "equivalentProperty"))
            .collect();
        assert_eq!(chain.len(), 2);
        assert_eq!(reified(&output.triples), 2);
        assert_eq!(&output.root, chain[1]);
        for (row, binary) in chain.into_iter().zip(pairs) {
            assert_eq!(
                decode(row, output.triples.clone()).unwrap(),
                binary.with_annotations(note())
            );
        }
    }
}

/// An interior inverse operand is translated once per pairwise main triple:
/// its `owl:inverseOf` blank node may be the object of one triple only.
#[test]
fn nary_equivalent_properties_translate_an_interior_inverse_per_triple() {
    let expected = Axiom::equivalent_object_properties(vec![
        op("p"),
        ObjectPropertyExpression::inverse_of(ex("q")),
        op("r"),
    ])
    .unwrap();
    let Axiom::EquivalentObjectProperties { properties, .. } = &expected else {
        unreachable!("constructed as EquivalentObjectProperties")
    };
    let output = map(&expected);
    let inverses = output
        .triples
        .iter()
        .filter(|row| row.predicate() == &vocab(OWL, "inverseOf"))
        .count();
    assert_eq!(inverses, 2);
    let chain: Vec<&Triple> = output
        .triples
        .iter()
        .filter(|row| row.predicate() == &vocab(OWL, "equivalentProperty"))
        .collect();
    for (row, pair) in chain.into_iter().zip(properties.as_slice().windows(2)) {
        let binary = Axiom::equivalent_object_properties(pair.to_vec()).unwrap();
        assert_eq!(decode(row, output.triples.clone()).unwrap(), binary);
    }
}
