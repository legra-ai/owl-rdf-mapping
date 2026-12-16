mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, map_axiom, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, Individual, ObjectPropertyExpression,
    SubObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::*;

fn root() -> Triple {
    triple(
        Subject::Iri(iri("urn:sub")),
        RDFS,
        "subPropertyOf",
        Term::Iri(iri("urn:super")),
    )
}

#[test]
fn typed_named_object_and_data_subproperties_round_trip() {
    for (axiom, kind) in [
        (
            Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(ObjectPropertyExpression::named(iri(
                    "urn:sub",
                ))),
                ObjectPropertyExpression::named(iri("urn:super")),
            ),
            "ObjectProperty",
        ),
        (
            Axiom::SubDataPropertyOf {
                sub_property: iri("urn:sub"),
                super_property: iri("urn:super"),
                annotations: Default::default(),
            },
            "DatatypeProperty",
        ),
    ] {
        let axiom = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:meaning")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert_eq!(mapped.root, root());
        let mut rows = mapped.triples;
        rows.extend([declaration("urn:sub", kind), declaration("urn:super", kind)]);
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &limits,
                &cancel
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn refuses_mixed_and_ambiguous_property_typing() {
    let root = root();
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    for (declarations, offending_operand) in [
        (
            vec![
                declaration("urn:sub", "ObjectProperty"),
                declaration("urn:super", "DatatypeProperty"),
            ],
            "urn:super",
        ),
        (
            vec![
                declaration("urn:sub", "ObjectProperty"),
                declaration("urn:sub", "DatatypeProperty"),
                declaration("urn:super", "ObjectProperty"),
            ],
            "urn:sub",
        ),
        (vec![declaration("urn:sub", "ObjectProperty")], "urn:super"),
    ] {
        let mut rows = vec![root.clone()];
        rows.extend(declarations);
        assert!(matches!(
            run(read_axiom(&root, &Graph::new(rows), &limits, &cancel)),
            Err(ReadError::Mapping(MappingError::PropertyTyping(property))) if property == offending_operand
        ));
    }
}

#[test]
fn rejects_subproperty_predicate_in_assertion_position() {
    let axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri(&format!("{RDFS}subPropertyOf"))),
        Individual::Named(iri("urn:sub")),
        Individual::Named(iri("urn:super")),
    );
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:scope"),
            &Limits::default(),
            &CancellationToken::default()
        ),
        Err(MappingError::Unsupported(
            "assertion predicate collides with a structural mapping rule"
        ))
    ));
}
