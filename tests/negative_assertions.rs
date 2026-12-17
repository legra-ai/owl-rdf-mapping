mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, Individual, ObjectPropertyExpression,
    OwlLiteral,
};
use rdf_structural_model::{BlankNodeId, Subject, Term};
use support::map_axiom;
use support::*;

#[test]
fn negative_object_and_data_assertions_round_trip_with_direct_annotations() {
    let anonymous =
        Individual::Anonymous(BlankNodeId::try_new(iri("urn:input"), "x".to_owned()).unwrap());
    let named = Individual::named(iri("urn:n"));
    let note = Annotation::new(iri("urn:note"), AnnotationValue::Iri(iri("urn:v")))
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:detail"),
            AnnotationValue::Literal(OwlLiteral::string("detail")),
        )]));
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    for (axiom, property_type, target_field) in [
        (
            Axiom::negative_object_property_assertion(
                ObjectPropertyExpression::inverse_of(iri("urn:p")),
                named,
                anonymous.clone(),
            ),
            "ObjectProperty",
            "targetIndividual",
        ),
        (
            Axiom::NegativeDataPropertyAssertion {
                property: iri("urn:p"),
                source: anonymous,
                value: OwlLiteral::string("value"),
                annotations: AxiomAnnotations::empty(),
            },
            "DatatypeProperty",
            "targetValue",
        ),
    ] {
        let axiom = axiom.with_annotations(AxiomAnnotations::new(vec![note.clone()]));
        let mapped = map_axiom(&axiom, iri("urn:generated"), &limits, &cancellation).unwrap();
        let node = mapped.root.subject();
        assert!(matches!(node, Subject::BlankNode(_)));
        assert_eq!(mapped.root.predicate(), &vocab(RDF, "type"));
        assert_eq!(
            mapped.root.object(),
            &Term::Iri(vocab(OWL, "NegativePropertyAssertion"))
        );
        assert!(mapped.triples.contains(&triple(
            node.clone(),
            "urn:",
            "note",
            Term::Iri(iri("urn:v"))
        )));
        assert!(
            mapped
                .triples
                .iter()
                .any(|row| row.subject() == node && row.predicate() == &vocab(OWL, target_field))
        );
        assert!(
            !mapped
                .triples
                .iter()
                .any(|row| row.object() == &Term::Iri(vocab(OWL, "Axiom")))
        );
        let mut rows = mapped.triples;
        rows.push(declaration("urn:p", property_type));
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows.clone()),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancellation
            ))
            .unwrap(),
            axiom
        );
        rows.push(triple(
            node.clone(),
            OWL,
            if target_field == "targetValue" {
                "targetIndividual"
            } else {
                "targetValue"
            },
            Term::Iri(iri("urn:wrong")),
        ));
        assert!(matches!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancellation
            )),
            Err(ReadError::Mapping(MappingError::Malformed(_)))
        ));
    }
}

#[test]
fn negative_descriptor_fields_and_type_cannot_be_authored_as_ordinary_annotations() {
    let axiom = Axiom::negative_object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        Individual::named(iri("urn:s")),
        Individual::named(iri("urn:o")),
    );
    let annotated = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        vocab(OWL, "sourceIndividual"),
        AnnotationValue::Iri(iri("urn:wrong")),
    )]));
    assert!(matches!(
        map_axiom(
            &annotated,
            iri("urn:generated"),
            &Limits::default(),
            &CancellationToken::default()
        ),
        Err(MappingError::Unsupported(_))
    ));

    let class_assertion = Axiom::class_assertion(
        owl_structural_model::ClassExpression::named(vocab(OWL, "NegativePropertyAssertion")),
        Individual::named(iri("urn:wrong")),
    );
    assert!(matches!(
        map_axiom(
            &class_assertion,
            iri("urn:generated"),
            &Limits::default(),
            &CancellationToken::default()
        ),
        Err(MappingError::Unsupported(_))
    ));
}
