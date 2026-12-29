mod support;

use owl_rdf_mapping::{CancellationToken, LimitReached, Limits, MappingError};
use owl_structural_model::{Axiom, AxiomAnnotations, ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::{Subject, Term};
use std::num::NonZeroUsize;
use support::map_axiom;
use support::{RDFS, iri, triple};

/// Less than any axiom takes with a term of this many bytes.
const AXIOM: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

fn axiom(domain: bool, property: ObjectPropertyExpression, class: ClassExpression) -> Axiom {
    let annotations = AxiomAnnotations::empty();
    if domain {
        Axiom::ObjectPropertyDomain {
            property,
            domain: class,
            annotations,
        }
    } else {
        Axiom::ObjectPropertyRange {
            property,
            range: class,
            annotations,
        }
    }
}

#[test]
fn maps_named_property_domains_and_ranges_to_the_rdfs_schema_predicates() {
    for (is_domain, predicate) in [(true, "domain"), (false, "range")] {
        let axiom = axiom(
            is_domain,
            ObjectPropertyExpression::named(iri("urn:property")),
            ClassExpression::named(iri("urn:class")),
        );
        let mapped = map_axiom(
            &axiom,
            iri("urn:fixture"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        let expected = triple(
            Subject::Iri(iri("urn:property")),
            RDFS,
            predicate,
            Term::Iri(iri("urn:class")),
        );
        assert_eq!(mapped.root, expected);
        assert_eq!(mapped.triples, [expected]);
    }
}

#[test]
fn observes_the_input_byte_budget_for_named_domain_and_range_operands() {
    let axiom = axiom(
        true,
        ObjectPropertyExpression::named(iri(&format!("urn:{}", "p".repeat(AXIOM.get())))),
        ClassExpression::named(iri("urn:class")),
    );
    let limits = Limits {
        axiom_bytes: AXIOM,
        ..Default::default()
    };
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:fixture"),
            &limits,
            &CancellationToken::default(),
        ),
        Err(MappingError::Limit(LimitReached::AxiomBytes(AXIOM)))
    ));
}

#[test]
fn complex_object_range_preserves_inverse_property_and_class_expression() {
    let expected = axiom(
        false,
        ObjectPropertyExpression::inverse_of(iri("urn:property")),
        ClassExpression::object_complement_of(ClassExpression::named(iri("urn:class"))),
    );
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mapped = map_axiom(&expected, iri("urn:fixture"), &limits, &cancellation).unwrap();
    let mut rows = mapped.triples;
    rows.push(support::declaration("urn:property", "ObjectProperty"));
    assert_eq!(
        support::run(owl_rdf_mapping::read_axiom(
            &mapped.root,
            &support::Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        ))
        .unwrap(),
        expected
    );
}

#[test]
fn decodes_named_object_domains_and_ranges_with_annotations() {
    use owl_rdf_mapping::read_axiom;
    use owl_structural_model::{Annotation, AnnotationValue};
    use support::{Graph, declaration, run};

    for is_domain in [true, false] {
        let axiom = axiom(
            is_domain,
            ObjectPropertyExpression::named(iri("urn:property")),
            ClassExpression::named(iri("urn:class")),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:annotation"),
            AnnotationValue::Iri(iri("urn:note")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        let mut rows = mapped.triples;
        rows.push(declaration("urn:property", "ObjectProperty"));
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn refuses_wrong_property_typing_and_datatype_classes() {
    use owl_rdf_mapping::{ReadError, read_axiom};
    use support::{Graph, declaration, run};

    let root = triple(
        Subject::Iri(iri("urn:property")),
        RDFS,
        "range",
        Term::Iri(iri("urn:class")),
    );
    for types in [&[][..], &["AnnotationProperty", "ObjectProperty"][..]] {
        let mut rows = vec![root.clone()];
        rows.extend(types.iter().map(|kind| declaration("urn:property", kind)));
        let error = run(read_axiom(
            &root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default(),
        ))
        .unwrap_err();
        assert!(
            matches!(
                error,
                ReadError::Mapping(MappingError::PropertyTyping { .. })
            ),
            "{error:?}"
        );
    }
    let rows = vec![
        root.clone(),
        declaration("urn:property", "ObjectProperty"),
        triple(
            Subject::Iri(iri("urn:class")),
            support::RDF,
            "type",
            Term::Iri(iri(&format!("{RDFS}Datatype"))),
        ),
    ];
    assert!(matches!(
        run(read_axiom(
            &root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Malformed(
            "datatype used as class expression"
        )))
    ));
}

#[test]
fn rejects_assertions_whose_predicates_collide_with_domain_range_mapping() {
    use owl_structural_model::Individual;
    for local in ["domain", "range"] {
        let axiom: Axiom = Axiom::object_property_assertion(
            ObjectPropertyExpression::named(iri(&format!("{RDFS}{local}"))),
            Individual::Named(iri("urn:p")),
            Individual::Named(iri("urn:c")),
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
}

#[test]
fn inverse_object_property_schema_round_trips_the_operand_and_annotations() {
    use owl_rdf_mapping::{ReadError, read_axiom};
    use owl_structural_model::{Annotation, AnnotationValue};
    use support::{Graph, OWL, declaration, run};

    for (is_domain, local) in [(true, "domain"), (false, "range")] {
        let axiom = axiom(
            is_domain,
            ObjectPropertyExpression::inverse_of(iri("urn:property")),
            ClassExpression::named(iri("urn:class")),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:description")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert!(matches!(mapped.root.subject(), Subject::BlankNode(_)));
        assert_eq!(mapped.root.predicate().as_str(), format!("{RDFS}{local}"));
        assert!(mapped.triples.contains(&triple(
            mapped.root.subject().clone(),
            OWL,
            "inverseOf",
            Term::Iri(iri("urn:property")),
        )));
        let mut rows = mapped.triples;
        rows.push(declaration("urn:property", "ObjectProperty"));
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows.clone()),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            ))
            .unwrap(),
            axiom
        );
        rows.push(declaration("urn:property", "DatatypeProperty"));
        assert!(matches!(
            run(read_axiom(&mapped.root, &Graph::new(rows), &owl_rdf_mapping::DocumentDeclarations, &limits, &cancel)),
            Err(ReadError::Mapping(MappingError::PropertyTyping { property, .. })) if property == "urn:property"
        ));
    }
}
